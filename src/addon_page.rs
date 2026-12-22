// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use hyperion_shared::addon::shown_text;
use serde_json::Value;

const PAGE_BYTES: usize = 2 * 1024 * 1024;
const MENU_BYTES: usize = 4096;
const ITEMS: usize = 200;
const OPTIONS: usize = 12;
const TITLE: usize = 120;
const HINT: usize = 300;
const TEXT: usize = 1000;
const VALUE: usize = 1000;
pub const MENUS: usize = 3;
const MENU_LABEL: usize = 40;
const TOAST: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Section,
    Text,
    Switch,
    Select,
    Input,
    Button,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: Kind,
    pub cb: u64,
    pub title: String,
    pub hint: String,
    pub value: String,
    pub placeholder: String,
    pub on: bool,
    pub options: Vec<(String, String)>,
    pub index: i32,
    pub off: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub cb: u64,
    pub label: String,
    pub track: bool,
    pub playlist: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ui {
    Page(Vec<Item>),
    Menu(Menu),
    Unmenu(u64),
    Toast(String),
}

fn text(v: &Value, k: &str, max: usize) -> Result<String, String> {
    match &v[k] {
        Value::Null => Ok(String::new()),
        Value::String(s) => Ok(shown_text(s, max)),
        _ => Err(format!("{k}: нужна строка")),
    }
}

fn need(v: &Value, k: &str, max: usize) -> Result<String, String> {
    let t = text(v, k, max)?;
    if t.is_empty() {
        Err(format!("{k}: нужна непустая строка"))
    } else {
        Ok(t)
    }
}

fn flag(v: &Value, k: &str) -> Result<bool, String> {
    match &v[k] {
        Value::Null => Ok(false),
        Value::Bool(b) => Ok(*b),
        _ => Err(format!("{k}: нужно true или false")),
    }
}

fn options(v: &Value) -> Result<Vec<(String, String)>, String> {
    let a = v["options"].as_array().filter(|a| !a.is_empty() && a.len() <= OPTIONS).ok_or(format!("options: от 1 до {OPTIONS} вариантов"))?;
    let mut out: Vec<(String, String)> = Vec::new();
    for o in a {
        let (value, title) = match o {
            Value::String(s) => (s.clone(), shown_text(s, TITLE)),
            o => (o["value"].as_str().ok_or("options: value строкой")?.to_string(), need(o, "title", TITLE)?),
        };
        if value.len() > VALUE || title.is_empty() || out.iter().any(|x| x.0 == value) {
            return Err("options: значения не должны повторяться".into());
        }
        out.push((value, title));
    }
    Ok(out)
}

fn item(v: &Value) -> Result<Item, String> {
    let (kind, fields): (Kind, &[&str]) = match v["type"].as_str().unwrap_or_default() {
        "section" => (Kind::Section, &["title"]),
        "text" => (Kind::Text, &["text"]),
        "switch" => (Kind::Switch, &["title", "hint", "value", "disabled"]),
        "select" => (Kind::Select, &["title", "hint", "value", "options", "disabled"]),
        "input" => (Kind::Input, &["title", "hint", "value", "placeholder", "disabled"]),
        "button" => (Kind::Button, &["title", "hint", "label", "disabled"]),
        t => return Err(format!("type: {:?}", shown_text(t, 40))),
    };
    if let Some(k) = v.as_object().and_then(|o| o.keys().find(|k| !fields.contains(&k.as_str()) && !["type", "cb"].contains(&k.as_str()))) {
        return Err(format!("незнакомое поле {:?}", shown_text(k, 40)));
    }
    let mut i = Item {
        kind,
        cb: v["cb"].as_u64().unwrap_or(0),
        title: if kind == Kind::Text { need(v, "text", TEXT)? } else { need(v, "title", TITLE)? },
        hint: text(v, "hint", HINT)?,
        value: String::new(),
        placeholder: text(v, "placeholder", TITLE)?,
        on: false,
        options: Vec::new(),
        index: 0,
        off: flag(v, "disabled")?,
    };
    match kind {
        Kind::Switch => i.on = flag(v, "value")?,
        Kind::Select => {
            i.options = options(v)?;
            let cur = v["value"].as_str().unwrap_or_default();
            i.index = i.options.iter().position(|o| o.0 == cur).ok_or("value: такого варианта нет в options")? as i32;
        }
        Kind::Input => i.value = text(v, "value", VALUE)?,
        Kind::Button => i.value = need(v, "label", MENU_LABEL)?,
        Kind::Section | Kind::Text => {}
    }
    Ok(i)
}

pub fn page(json: &str) -> Result<Vec<Item>, String> {
    if json.len() > PAGE_BYTES {
        return Err("страница: слишком много данных".into());
    }
    let v: Value = serde_json::from_str(json).map_err(|_| "страница: нужен список деталей")?;
    let a = v.as_array().ok_or("страница: нужен список деталей")?;
    if a.len() > ITEMS {
        return Err(format!("страница: не больше {ITEMS} деталей"));
    }
    a.iter().enumerate().map(|(n, v)| item(v).map_err(|e| format!("деталь {n}: {e}"))).collect()
}

pub fn menu(cb: u64, json: &str) -> Result<Menu, String> {
    if json.len() > MENU_BYTES {
        return Err("пункт меню: слишком много данных".into());
    }
    let v: Value = serde_json::from_str(json).map_err(|_| "пункт меню")?;
    let on = |k: &str| v["on"].as_array().is_some_and(|a| a.iter().any(|x| x == k));
    let m = Menu { cb, label: need(&v, "label", MENU_LABEL)?, track: on("track"), playlist: on("playlist") };
    let all = v["on"].as_array().map(Vec::len).unwrap_or(0);
    if all == 0 || all != usize::from(m.track) + usize::from(m.playlist) {
        return Err("пункт меню: \"track\", \"playlist\" или оба".into());
    }
    Ok(m)
}

pub fn toast(s: &str) -> Result<String, String> {
    let t = shown_text(s, TOAST);
    if t.is_empty() {
        Err("пустое сообщение".into())
    } else {
        Ok(t)
    }
}

pub fn changed(i: &Item, on: bool, index: i32, value: &str) -> Option<Value> {
    if i.off {
        return None;
    }
    match i.kind {
        Kind::Switch => Some(on.into()),
        Kind::Select => i.options.get(index.max(0) as usize).map(|o| o.0.as_str().into()),
        Kind::Input => Some(value.chars().take(VALUE).collect::<String>().into()),
        Kind::Button => Some(Value::Null),
        Kind::Section | Kind::Text => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn one(v: Value) -> Result<Item, String> {
        page(&json!([v]).to_string()).map(|mut p| p.remove(0))
    }

    #[test]
    fn items() {
        let i = one(json!({"type":"select","title":" Не\nповторять ","options":[{"value":"1","title":"Сегодня"},"два"],"value":"два","cb":7})).unwrap();
        assert_eq!((i.kind, i.cb, i.title.as_str(), i.index, i.options.len()), (Kind::Select, 7, "Не повторять", 1, 2));
        assert_eq!(changed(&i, false, 0, ""), Some("1".into()));
        assert_eq!((changed(&i, false, 9, ""), changed(&i, false, -1, "")), (None, Some("1".into())));
        let i = one(json!({"type":"switch","title":"a\u{202e}b\u{200b}","value":true})).unwrap();
        assert_eq!((i.title.as_str(), i.on, changed(&i, false, 0, "")), ("ab", true, Some(false.into())));
        assert_eq!(changed(&Item { off: true, ..i }, true, 0, ""), None);
        assert_eq!(one(json!({"type":"text","text":"x".repeat(5000)})).unwrap().title.len(), TEXT);
        for bad in [
            json!({"type":"html","title":"a"}),
            json!({"type":"button","title":"a"}),
            json!({"type":"switch","title":""}),
            json!({"type":"switch","title":"a","value":"да"}),
            json!({"type":"switch","title":"a","onclick":"b"}),
            json!({"type":"select","title":"a","options":[],"value":""}),
            json!({"type":"select","title":"a","options":["1","1"],"value":"1"}),
            json!({"type":"select","title":"a","options":["1"],"value":"2"}),
            json!({"type":"input","title":{"a":1}}),
            json!(1),
        ] {
            assert!(one(bad.clone()).is_err(), "{bad}");
        }
        assert_eq!(page("[]"), Ok(vec![]));
        assert!(page("{}").is_err() && page(&json!(vec![json!({"type":"text","text":"a"}); ITEMS + 1]).to_string()).is_err());
    }

    #[test]
    fn menus() {
        let m = menu(3, r#"{"label":"Разрешить повтор","on":["track"]}"#).unwrap();
        assert_eq!((m.cb, m.track, m.playlist), (3, true, false));
        for bad in [r#"{"label":"a","on":[]}"#, r#"{"label":"a","on":["album"]}"#, r#"{"label":"a","on":["track","track"]}"#, r#"{"label":" ","on":["track"]}"#, r#"{"on":["track"]}"#] {
            assert!(menu(1, bad).is_err(), "{bad}");
        }
        assert!(toast(" \n").is_err());
    }
}
