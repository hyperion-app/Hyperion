// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::addons::{self, Addon, Offer, Trust, VERSION};
use hyperion_shared::addon::{Manifest, Release, EXT, MAX_RELEASE};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(6 * 3600);
const AGENT: &str = concat!("Hyperion/", env!("CARGO_PKG_VERSION"));

static FOUND: Mutex<Option<HashMap<String, (String, Release)>>> = Mutex::new(None);

type Fetch<'a> = &'a dyn Fn(&str, usize) -> Result<Vec<u8>, String>;

fn fetch(url: &str, max: usize) -> Result<Vec<u8>, String> {
    hyperion_shared::net::get_github(url, AGENT, max)
}

pub fn source(a: &Addon) -> Option<&Manifest> {
    let m = &a.pack.as_ref()?.manifest;
    (a.trust == Trust::Ok { catalog: false } && !m.updates.is_empty()).then_some(m)
}

pub fn found(a: &Addon) -> Option<Release> {
    let m = source(a)?;
    let g = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    let (key, r) = g.as_ref()?.get(&a.id)?;
    (*key == m.author_key && fresh(r, m)).then(|| r.clone())
}

fn fresh(r: &Release, m: &Manifest) -> bool {
    hyperion_shared::newer(&r.version, &m.version) && (r.min_hyperion.is_empty() || !hyperion_shared::newer(&r.min_hyperion, VERSION))
}

fn keep(m: &Manifest, r: Option<Release>) {
    let mut g = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    match r {
        Some(r) => drop(map.insert(m.id.clone(), (m.author_key.clone(), r))),
        None => drop(map.remove(&m.id)),
    }
}

pub fn refresh(done: impl Fn() + Send + 'static) {
    static BUSY: AtomicBool = AtomicBool::new(false);
    let all: Vec<Manifest> = addons::list().iter().filter_map(source).cloned().collect();
    if all.is_empty() || BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let base = hyperion_shared::data_dir();
        for m in &all {
            keep(m, from_disk(&base, m));
        }
        done();
        for m in all.iter().filter(|m| due(&base, &m.id)) {
            match from_net(&base, m, &fetch) {
                Ok(r) => {
                    if fresh(&r, m) {
                        crate::log(&format!("дополнение {}: у автора версия {}, стоит {}", m.id, r.version, m.version));
                    }
                    keep(m, Some(r));
                    done();
                }
                Err(e) => crate::log(&format!("дополнение {}: обновления: {e}", m.id)),
            }
        }
        BUSY.store(false, Ordering::SeqCst);
    });
}

fn file(base: &Path, id: &str, ext: &str) -> PathBuf {
    base.join("addons-updates").join(format!("{id}.{ext}"))
}

fn due(base: &Path, id: &str) -> bool {
    let mark = file(base, id, "checked");
    let recent = std::fs::metadata(&mark).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e < EVERY);
    !recent && crate::addon_vm::write_file(&mark, b"").is_ok()
}

fn from_disk(base: &Path, m: &Manifest) -> Option<Release> {
    Release::verify(&std::fs::read(file(base, &m.id, "json")).ok()?, &m.id, &m.author_key).ok()
}

fn from_net(base: &Path, m: &Manifest, fetch: Fetch) -> Result<Release, String> {
    let bytes = fetch(&m.release_url("json"), MAX_RELEASE)?;
    let at = file(base, &m.id, "json");
    let r = Release::verify(&bytes, &m.id, &m.author_key).inspect_err(|_| drop(std::fs::remove_file(&at)))?;
    let _ = crate::addon_vm::write_file(&at, &bytes);
    Ok(r)
}

pub fn forget(id: &str) {
    if let Some(m) = FOUND.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        m.remove(id);
    }
    forget_in(&hyperion_shared::data_dir(), id);
}

fn forget_in(base: &Path, id: &str) {
    for ext in ["json", "checked"] {
        let _ = std::fs::remove_file(file(base, id, ext));
    }
}

pub fn download(m: &Manifest) -> Result<Offer, String> {
    let base = hyperion_shared::data_dir();
    let r = download_with(&base, m, &fetch);
    keep(m, from_disk(&base, m));
    r
}

fn download_with(base: &Path, m: &Manifest, fetch: Fetch) -> Result<Offer, String> {
    let r = from_net(base, m, fetch)?;
    if !fresh(&r, m) {
        return Err(format!("у автора версия {}, стоит {}", r.version, m.version));
    }
    let bytes = fetch(&m.release_url(EXT), r.size as usize)?;
    let pack = Arc::new(r.open(&bytes, &m.author_key, Some(VERSION)).map_err(|e| e.to_string())?);
    Ok(Offer { bytes, pack, catalog: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::sample_keyed;
    use base64::Engine;
    use ed25519_dalek::Signer;
    use hyperion_shared::addon::parse;
    use serde_json::json;
    use std::cell::RefCell;

    const SITE: &str = "https://github.com/author/addon/releases/latest/download/sample.";

    fn release(with: serde_json::Value, js: &str, key: u8) -> (Vec<u8>, Vec<u8>) {
        let mut w = json!({"updates": "https://github.com/author/addon"});
        for (k, v) in with.as_object().unwrap() {
            w[k] = v.clone();
        }
        let file = sample_keyed(w, js, key);
        let r = record(&file, key, |_| {});
        (file, r)
    }

    fn record(file: &[u8], key: u8, change: impl Fn(&mut Release)) -> Vec<u8> {
        let mut r = Release::of(&parse(file, None).unwrap(), file.len() as u64);
        change(&mut r);
        let sk = ed25519_dalek::SigningKey::from_bytes(&[key; 32]);
        r.sig = base64::engine::general_purpose::STANDARD.encode(sk.sign(&r.to_sign()).to_bytes());
        serde_json::to_vec(&r).unwrap()
    }

    #[test]
    fn author_page() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp").join("addons-test").join(format!("updates-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let site: RefCell<HashMap<String, Vec<u8>>> = RefCell::new(HashMap::new());
        let put = |(file, rec): (Vec<u8>, Vec<u8>)| {
            site.borrow_mut().insert(format!("{SITE}hyperion"), file);
            site.borrow_mut().insert(format!("{SITE}json"), rec);
        };
        let get = |u: &str, max: usize| match site.borrow().get(u) {
            Some(b) if b.len() > max => Err("ответ больше ожидаемого".to_string()),
            Some(b) => Ok(b.clone()),
            None => Err("ответ 404".to_string()),
        };
        let (v1, r1) = release(json!({"version":"1.0"}), "1", 3);
        let m = parse(&v1, None).unwrap().manifest;
        assert_eq!(from_net(&base, &m, &get).unwrap_err(), "ответ 404");
        assert_eq!(from_net(&base, &m, &|_, _| Err("нет связи".into())).unwrap_err(), "нет связи");
        put((v1.clone(), r1.clone()));
        assert!(!fresh(&from_net(&base, &m, &get).unwrap(), &m));
        assert!(download_with(&base, &m, &get).is_err());
        let v2 = release(json!({"version":"1.10"}), "2", 3);
        put(v2.clone());
        assert!(fresh(&from_net(&base, &m, &get).unwrap(), &m));
        assert_eq!(from_disk(&base, &m).unwrap().version, "1.10");
        let o = download_with(&base, &m, &get).unwrap();
        assert!(!o.catalog && o.bytes == v2.0 && o.pack.main == "2");
        put((v1.clone(), r1));
        assert!(download_with(&base, &o.pack.manifest, &get).unwrap_err().contains("версия 1.0, стоит 1.10"));
        put(release(json!({"version":"3.0","min_hyperion":"99.0"}), "3", 3));
        assert!(!fresh(&from_net(&base, &m, &get).unwrap(), &m));
        put(release(json!({"version":"3.0"}), "3", 4));
        assert!(download_with(&base, &m, &get).unwrap_err().contains("подпись"));
        assert!(from_disk(&base, &m).is_none());
        put((release(json!({"version":"1.10"}), "9", 3).0, v2.1.clone()));
        assert!(download_with(&base, &m, &get).unwrap_err().contains("не тот файл"));
        for f in [release(json!({"version":"3.0"}), "3", 4).0, addons::sample(json!({"version":"3.0"}), "3")] {
            let rec = record(&f, 3, |_| {});
            put((f, rec));
            assert!(download_with(&base, &m, &get).is_err());
        }
        let f = sample_keyed(json!({"id":"other","version":"3.0"}), "3", 3);
        let rec = record(&f, 3, |_| {});
        put((f.clone(), rec));
        assert!(download_with(&base, &m, &get).unwrap_err().contains("другого"));
        let rec = record(&f, 3, |r| r.id = "sample".into());
        put((f, rec));
        assert!(download_with(&base, &m, &get).is_err());
        put((v2.0.clone(), vec![b' '; MAX_RELEASE + 1]));
        assert!(download_with(&base, &m, &get).unwrap_err().contains("больше"));
        let mut long = v2.0.clone();
        long.push(0);
        put((long, v2.1.clone()));
        assert!(download_with(&base, &m, &get).unwrap_err().contains("больше"));
        assert!(due(&base, "sample") && !due(&base, "sample") && due(&base, "other"));
        assert!(from_disk(&base, &m).is_some());
        forget_in(&base, "sample");
        assert!(from_disk(&base, &m).is_none() && due(&base, "sample"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn who() {
        let p = Arc::new(parse(&release(json!({}), "1", 3).0, None).unwrap());
        let a = |trust, pack| Addon { id: "sample".into(), name: String::new(), path: PathBuf::new(), trust, pack: Some(pack) };
        assert!(source(&a(Trust::Ok { catalog: false }, p.clone())).is_some());
        for t in [Trust::Ok { catalog: true }, Trust::Changed, Trust::New] {
            assert!(source(&a(t, p.clone())).is_none());
        }
        let plain = Arc::new(parse(&addons::sample(json!({}), "1"), None).unwrap());
        assert!(source(&a(Trust::Ok { catalog: false }, plain)).is_none());
    }
}
