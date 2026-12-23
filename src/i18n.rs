// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

pub const LANGS: [(&str, &str); 4] = [("", "Русский"), ("en", "English"), ("uk", "Українська"), ("pl", "Polski")];

static CUR: AtomicUsize = AtomicUsize::new(0);

const PO: [&str; 3] = [
    include_str!("../translations/en/LC_MESSAGES/hyperion.po"),
    include_str!("../translations/uk/LC_MESSAGES/hyperion.po"),
    include_str!("../translations/pl/LC_MESSAGES/hyperion.po"),
];

#[derive(Default)]
struct Catalog {
    one: HashMap<String, String>,
    many: HashMap<String, Vec<String>>,
}

fn catalogs() -> &'static [Catalog; 3] {
    static C: OnceLock<[Catalog; 3]> = OnceLock::new();
    C.get_or_init(|| PO.map(parse))
}

fn parse(text: &str) -> Catalog {
    let mut c = Catalog::default();
    let (mut id, mut plural, mut strs) = (String::new(), false, Vec::<String>::new());
    let mut field = 0u8;
    let flush = |id: &mut String, plural: &mut bool, strs: &mut Vec<String>, c: &mut Catalog| {
        if !id.is_empty() && strs.iter().any(|s| !s.is_empty()) {
            if *plural {
                c.many.insert(id.clone(), strs.clone());
            } else {
                c.one.insert(id.clone(), strs[0].clone());
            }
        }
        id.clear();
        strs.clear();
        *plural = false;
    };
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("msgid_plural ") {
            plural = true;
            field = 2;
            let _ = unquote(rest);
        } else if let Some(rest) = line.strip_prefix("msgid ") {
            flush(&mut id, &mut plural, &mut strs, &mut c);
            id = unquote(rest);
            field = 1;
        } else if let Some(rest) = line.strip_prefix("msgstr") {
            let q = rest.find('"').unwrap_or(rest.len());
            strs.push(unquote(&rest[q..]));
            field = 3;
        } else if line.starts_with('"') {
            let s = unquote(line);
            match field {
                1 => id.push_str(&s),
                3 => {
                    if let Some(last) = strs.last_mut() {
                        last.push_str(&s);
                    }
                }
                _ => {}
            }
        }
    }
    flush(&mut id, &mut plural, &mut strs, &mut c);
    c
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(s);
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(ch) = it.next() {
        if ch == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn index_of(code: &str) -> Option<usize> {
    LANGS.iter().position(|(c, _)| *c == code)
}

pub fn system() -> usize {
    use windows::Win32::Globalization::GetUserDefaultUILanguage;
    match unsafe { GetUserDefaultUILanguage() } & 0x3ff {
        0x19 => 0,
        0x22 => 2,
        0x15 => 3,
        _ => 1,
    }
}

pub fn select(i: usize) {
    let i = i.min(LANGS.len() - 1);
    CUR.store(i, Ordering::Relaxed);
    if let Err(e) = slint::select_bundled_translation(LANGS[i].0) {
        crate::log(&format!("язык окна {}: {e:?}", LANGS[i].1));
    }
}

pub fn set(i: usize) {
    CUR.store(i.min(LANGS.len() - 1), Ordering::Relaxed);
}

pub fn current() -> usize {
    CUR.load(Ordering::Relaxed)
}

pub fn tr(s: &str) -> String {
    let i = current();
    if i == 0 {
        return s.to_string();
    }
    catalogs()[i - 1].one.get(s).cloned().unwrap_or_else(|| s.to_string())
}

pub fn all(s: &str) -> Vec<String> {
    let mut v = vec![s.to_string()];
    for c in catalogs() {
        if let Some(t) = c.one.get(s) {
            v.push(t.clone());
        }
    }
    v
}

pub fn fill(template: &str, args: &[String]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    let mut next = 0usize;
    while let Some(p) = rest.find('{') {
        out.push_str(&rest[..p]);
        let tail = &rest[p + 1..];
        let close = tail.find('}');
        let inner = close.map(|c| &tail[..c]);
        match inner {
            Some("") => {
                out.push_str(args.get(next).map(String::as_str).unwrap_or(""));
                next += 1;
                rest = &tail[1..];
            }
            Some(d) if d.chars().all(|c| c.is_ascii_digit()) && d.len() <= 2 => {
                out.push_str(d.parse::<usize>().ok().and_then(|i| args.get(i)).map(String::as_str).unwrap_or(""));
                rest = &tail[d.len() + 1..];
            }
            _ => {
                out.push('{');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn trn(n: u64, one: &str, few: &str, many: &str) -> String {
    trn_with(n, &n.to_string(), one, few, many)
}

pub fn trn_with(n: u64, shown: &str, one: &str, few: &str, many: &str) -> String {
    let i = current();
    let t = if i == 0 {
        [one, few, many][ru_form(n)].to_string()
    } else {
        match catalogs()[i - 1].many.get(one) {
            Some(forms) => {
                let k = match LANGS[i].0 {
                    "en" => (n != 1) as usize,
                    "uk" => ru_form(n),
                    "pl" => pl_form(n),
                    _ => 0,
                };
                forms.get(k).or(forms.last()).cloned().unwrap_or_default()
            }
            None => [one, few, many][ru_form(n)].to_string(),
        }
    };
    fill(&t, &[shown.to_string()])
}

fn ru_form(n: u64) -> usize {
    let (a, b) = (n % 10, n % 100);
    if a == 1 && b != 11 {
        0
    } else if (2..=4).contains(&a) && !(12..=14).contains(&b) {
        1
    } else {
        2
    }
}

fn pl_form(n: u64) -> usize {
    let (a, b) = (n % 10, n % 100);
    if n == 1 {
        0
    } else if (2..=4).contains(&a) && !(12..=14).contains(&b) {
        1
    } else {
        2
    }
}

#[macro_export]
macro_rules! tr {
    ($s:literal) => {
        $crate::i18n::tr($s)
    };
    ($s:literal, $($a:expr),+ $(,)?) => {
        $crate::i18n::fill(&$crate::i18n::tr($s), &[$(($a).to_string()),+])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn po_and_forms() {
        let c = parse("msgid \"\"\nmsgstr \"\"\n\"Language: en\\n\"\n\nmsgid \"Звук\"\nmsgstr \"Sound\"\n\nmsgid \"{} трек\"\nmsgid_plural \"{} треков\"\nmsgstr[0] \"{} track\"\nmsgstr[1] \"{} tracks\"\n\nmsgid \"Пусто\"\nmsgstr \"\"\n");
        assert_eq!(c.one.get("Звук").map(String::as_str), Some("Sound"));
        assert_eq!(c.many.get("{} трек").map(|v| v.len()), Some(2));
        assert!(!c.one.contains_key("Пусто"));
        assert_eq!([1, 2, 5, 11, 21, 22, 25, 112].map(ru_form), [0, 1, 2, 2, 0, 1, 2, 2]);
        assert_eq!([1, 2, 5, 12, 21, 22, 25].map(pl_form), [0, 1, 2, 2, 2, 1, 2]);
        assert_eq!(fill("Скачано {} из {}", &["1".into(), "2".into()]), "Скачано 1 из 2");
        assert_eq!(fill("{1} {0}, {2}", &["12".into(), "May".into(), "2025".into()]), "May 12, 2025");
        assert_eq!(fill("{x} {}", &["a".into()]), "{x} a");
    }
}
