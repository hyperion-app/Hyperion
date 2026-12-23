// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::addons::{seen_seq, set_revoked, set_seen_seq, Bad, Offer, VERSION};
use hyperion_shared::addon::{verify_index_with, Entry, Index, INDEX_ASSET, INDEX_SIG_ASSET, MAX_INDEX};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(3600);
const RETRY: Duration = Duration::from_secs(300);
const MAX_COUNTS: usize = 4 * 1024 * 1024;
const AGENT: &str = concat!("Hyperion/", env!("CARGO_PKG_VERSION"));

static NOW: Mutex<Option<Arc<Index>>> = Mutex::new(None);
static COUNTS: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Absent {
    Loading,
    Failed,
    Empty,
}

pub fn absent() -> Absent {
    if current().is_some() {
        Absent::Empty
    } else if BUSY.load(Ordering::SeqCst) {
        Absent::Loading
    } else if FAILED.load(Ordering::SeqCst) {
        Absent::Failed
    } else {
        Absent::Empty
    }
}

pub fn count(id: &str) -> Option<u64> {
    let g = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    Some(total(g.as_ref()?, id))
}

fn total(m: &HashMap<String, u64>, id: &str) -> u64 {
    let mine = |f: &str| f.strip_prefix(id).and_then(|r| r.strip_prefix('-')).and_then(|r| r.strip_suffix(".hyperion")).is_some_and(hyperion_shared::valid_version);
    m.iter().filter(|(f, _)| mine(f)).map(|(_, n)| *n).sum()
}

fn counts(b: &[u8]) -> Option<HashMap<String, u64>> {
    let v: serde_json::Value = serde_json::from_slice(b).ok()?;
    Some(v["assets"].as_array()?.iter().filter_map(|a| Some((a["name"].as_str()?.to_string(), a["download_count"].as_u64()?))).collect())
}

pub fn current() -> Option<Arc<Index>> {
    NOW.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn entry(id: &str) -> Option<Entry> {
    current()?.addons.iter().find(|e| e.id == id).cloned()
}

pub fn load() -> bool {
    if current().is_some() {
        return false;
    }
    let ix = from_disk(&hyperion_shared::data_dir(), hyperion_shared::pubkey_b64());
    let ok = ix.is_some();
    if let Some(ix) = ix {
        *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(ix));
    }
    ok
}

type Fetch<'a> = &'a dyn Fn(&str, usize) -> Result<Vec<u8>, String>;

fn fetch(file: &str, max: usize) -> Result<Vec<u8>, String> {
    let url = if file.ends_with(".hyperion") { hyperion_shared::addons_file_url(file) } else { hyperion_shared::addons_url(file) };
    hyperion_shared::net::get_small(&url, AGENT, max)
}

pub fn daily() {
    let day = Duration::from_secs(24 * 3600);
    let old = std::fs::metadata(folder(&hyperion_shared::data_dir()).join("checked")).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|e| e > day);
    if old && !crate::sys::addons_on().is_empty() {
        refresh(|| {});
    }
}

fn stop_revoked() {
    for a in crate::addons::list() {
        if a.trust == crate::addons::Trust::Revoked && crate::addon_host::running(&a.id) {
            crate::log(&format!("дополнение {}: отозвано, остановлено", a.id));
            crate::addon_host::set(&a.id, false);
        }
    }
}

pub fn refresh(done: impl Fn() + Send + 'static) {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let base = hyperion_shared::data_dir();
        let key = hyperion_shared::pubkey_b64();
        load();
        done();
        let have = current().is_some();
        if due(&base, if have { EVERY } else { RETRY }) {
            match from_net(&base, key, &fetch) {
                Ok(ix) => {
                    crate::log(&format!("каталог дополнений: список {}, дополнений {}", ix.seq, ix.addons.len()));
                    *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(ix));
                    FAILED.store(false, Ordering::SeqCst);
                    stop_revoked();
                }
                Err(e) => {
                    crate::log(&format!("каталог дополнений: {e}"));
                    FAILED.store(!e.contains("404"), Ordering::SeqCst);
                }
            }
        }
        if COUNTS.lock().unwrap_or_else(|e| e.into_inner()).is_none() && current().is_some_and(|i| !i.addons.is_empty()) {
            match hyperion_shared::net::get_small(&hyperion_shared::addons_counts_url(), AGENT, MAX_COUNTS).map(|b| counts(&b)) {
                Ok(Some(m)) => *COUNTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(m),
                Ok(None) => crate::log("скачивания дополнений: ответ не разобран"),
                Err(e) => crate::log(&format!("скачивания дополнений: {e}")),
            }
        }
        BUSY.store(false, Ordering::SeqCst);
        done();
    });
}

fn folder(base: &Path) -> PathBuf {
    base.join("addons-catalog")
}

fn due(base: &Path, every: Duration) -> bool {
    let mark = folder(base).join("checked");
    let fresh = std::fs::metadata(&mark).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e < every);
    !fresh && crate::addon_vm::write_file(&mark, b"").is_ok()
}

fn from_disk(base: &Path, key: &str) -> Option<Index> {
    let d = folder(base);
    let sig = std::fs::read_to_string(d.join(INDEX_SIG_ASSET)).ok()?;
    verify_index_with(key, &std::fs::read(d.join(INDEX_ASSET)).ok()?, &sig, seen_seq(base)).ok()
}

fn from_net(base: &Path, key: &str, fetch: Fetch) -> Result<Index, String> {
    let bytes = fetch(INDEX_ASSET, MAX_INDEX)?;
    let sig = fetch(INDEX_SIG_ASSET, 4096)?;
    let sig = String::from_utf8(sig).map_err(|_| "подпись не текст")?;
    let ix = verify_index_with(key, &bytes, &sig, seen_seq(base))?;
    set_seen_seq(base, ix.seq);
    set_revoked(base, &ix.revoked);
    let d = folder(base);
    let _ = crate::addon_vm::write_file(&d.join(INDEX_ASSET), &bytes);
    let _ = crate::addon_vm::write_file(&d.join(INDEX_SIG_ASSET), sig.as_bytes());
    Ok(ix)
}

pub fn download(e: &Entry) -> Result<Offer, Bad> {
    download_with(e, &fetch)
}

fn download_with(e: &Entry, fetch: Fetch) -> Result<Offer, Bad> {
    let bytes = fetch(&e.file, e.size as usize).map_err(|x| {
        crate::log(&format!("дополнение {}: {x}", e.id));
        Bad::Read
    })?;
    let pack = Arc::new(e.open(&bytes, Some(VERSION))?);
    Ok(Offer { bytes, pack, catalog: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::sample;
    use base64::Engine;
    use ed25519_dalek::Signer;
    use hyperion_shared::addon::{index_signed, parse};
    use serde_json::json;
    use std::cell::RefCell;

    #[test]
    fn downloads_counted() {
        let m = counts(br#"{"assets":[{"name":"no-repeats-1.0.hyperion","download_count":7},{"name":"no-repeats-1.1.hyperion","download_count":5},{"name":"no-repeats-plus-1.0.hyperion","download_count":100},{"name":"x"}]}"#).unwrap();
        assert_eq!((total(&m, "no-repeats"), total(&m, "no-repeats-plus"), total(&m, "no")), (12, 100, 0));
        assert!(counts(b"{}").is_none());
    }

    #[test]
    fn fetched_checked_kept() {
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp").join("addons-test").join(format!("catalog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let b64 = base64::engine::general_purpose::STANDARD;
        let sk = ed25519_dalek::SigningKey::from_bytes(&[5; 32]);
        let key = b64.encode(sk.verifying_key().to_bytes());
        let file = sample(json!({"permissions":["player"]}), "1");
        let e = Entry::of(&parse(&file, None).unwrap(), "sample-1.0.hyperion", file.len() as u64).unwrap();
        let site: RefCell<HashMap<String, Vec<u8>>> = RefCell::new(HashMap::new());
        let put = |seq: u64| {
            let b = serde_json::to_vec(&Index { format: 1, seq, addons: vec![e.clone()], revoked: vec![] }).unwrap();
            site.borrow_mut().insert(INDEX_SIG_ASSET.into(), b64.encode(sk.sign(&index_signed(&b)).to_bytes()).into_bytes());
            site.borrow_mut().insert(INDEX_ASSET.into(), b);
        };
        let get = |f: &str, max: usize| site.borrow().get(f).filter(|b| b.len() <= max).cloned().ok_or("ответ 404".to_string());
        assert_eq!(from_net(&base, &key, &get).unwrap_err(), "ответ 404");
        assert!(from_disk(&base, &key).is_none());
        put(3);
        assert_eq!(from_net(&base, &key, &get).unwrap().seq, 3);
        assert_eq!(from_disk(&base, &key).unwrap().addons, [e.clone()]);
        put(2);
        assert!(from_net(&base, &key, &get).unwrap_err().contains("старше"));
        assert_eq!(from_disk(&base, &key).unwrap().seq, 3);
        set_seen_seq(&base, 4);
        assert!(from_disk(&base, &key).is_none());
        assert!(from_net(&base, hyperion_shared::pubkey_b64(), &get).is_err());
        assert!(due(&base, EVERY) && !due(&base, EVERY) && due(&base, Duration::ZERO));
        assert!(matches!(download_with(&e, &get), Err(Bad::Read)));
        site.borrow_mut().insert(e.file.clone(), sample(json!({"permissions":["player"]}), "2"));
        assert!(matches!(download_with(&e, &get), Err(Bad::NotPackage(_))));
        site.borrow_mut().insert(e.file.clone(), file.clone());
        let o = download_with(&e, &get).unwrap();
        assert!(o.catalog && o.bytes == file);
        let _ = std::fs::remove_dir_all(&base);
    }
}
