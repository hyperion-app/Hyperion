// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

pub use hyperion_shared::addon::Bad;
use hyperion_shared::addon::{self as pkg, Package};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Trust {
    Ok { catalog: bool },
    Changed,
    New,
    Broken,
    Revoked,
}

#[derive(Clone, Debug)]
pub struct Addon {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub trust: Trust,
    pub pack: Option<Arc<Package>>,
}

fn base() -> PathBuf {
    hyperion_shared::data_dir()
}

pub fn dir() -> PathBuf {
    folder(&base())
}

fn folder(base: &Path) -> PathBuf {
    base.join("addons")
}

pub fn store_path(id: &str) -> PathBuf {
    base().join("addons-data").join(format!("{id}.json"))
}

pub fn lang() -> &'static str {
    match crate::i18n::LANGS[crate::i18n::current()].0 {
        "" => "ru",
        l => l,
    }
}

pub fn open_dir() {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let d = dir();
    let _ = std::fs::create_dir_all(&d);
    unsafe {
        ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(d.as_os_str()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

pub fn reveal(path: &Path) {
    if !path.is_file() {
        open_dir();
        return;
    }
    let p = path.to_path_buf();
    std::thread::spawn(move || unsafe {
        use windows::core::HSTRING;
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
        use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let pidl = ILCreateFromPathW(&HSTRING::from(p.as_os_str()));
        if !pidl.is_null() {
            if let Err(e) = SHOpenFolderAndSelectItems(pidl, None, 0) {
                crate::log(&format!("дополнение: показать файл {}: {e}", p.display()));
            }
            ILFree(Some(pidl));
        }
        if init {
            CoUninitialize();
        }
    });
}

fn stem_of(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn is_package(path: &Path) -> bool {
    path.extension().is_some_and(|x| x.eq_ignore_ascii_case(pkg::EXT))
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Allowed {
    pub sha256: String,
    pub name: String,
    #[serde(default)]
    pub catalog: bool,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub saw: Vec<pkg::Perm>,
    #[serde(default)]
    pub special: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Book {
    #[serde(default)]
    pub allowed: BTreeMap<String, Allowed>,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub revoked: Vec<String>,
}

fn read_book(base: &Path) -> Book {
    std::fs::read(base.join("addons.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn edit_book(base: &Path, f: impl FnOnce(&mut Book)) -> std::io::Result<()> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let old = read_book(base);
    let mut b = old.clone();
    f(&mut b);
    if b == old {
        return Ok(());
    }
    crate::addon_vm::write_file(&base.join("addons.json"), &serde_json::to_vec_pretty(&b).unwrap_or_default())
}

pub fn seen_seq(base: &Path) -> u64 {
    read_book(base).seq
}

pub fn set_seen_seq(base: &Path, seq: u64) {
    if let Err(e) = edit_book(base, |b| b.seq = b.seq.max(seq)) {
        crate::log(&format!("addons.json не записан: {e}"));
    }
}

pub fn allow(p: &Package, catalog: bool) -> std::io::Result<()> {
    allow_in(&base(), p, catalog)
}

fn allow_in(base: &Path, p: &Package, catalog: bool) -> std::io::Result<()> {
    edit_book(base, |b| {
        let m = &p.manifest;
        let was = b.allowed.remove(&m.id).unwrap_or_default();
        let mut saw = [was.saw, m.permissions.clone()].concat();
        saw.sort();
        saw.dedup();
        let special = was.special || !m.services.is_empty();
        b.allowed.insert(p.manifest.id.clone(), Allowed { sha256: p.sha256.clone(), name: p.manifest.name.clone(), catalog, key: p.manifest.author_key.clone(), saw, special });
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Other {
    Key,
    Unsigned,
}

pub fn other_author(p: &Package) -> Option<Other> {
    other_author_in(&base(), p)
}

fn other_author_in(base: &Path, p: &Package) -> Option<Other> {
    let known = read_book(base).allowed.remove(&p.manifest.id)?.key;
    if known.is_empty() || known == p.manifest.author_key {
        return None;
    }
    Some(if p.manifest.author_key.is_empty() { Other::Unsigned } else { Other::Key })
}

pub fn seen_before(id: &str) -> (Vec<pkg::Perm>, bool) {
    read_book(&base()).allowed.remove(id).map(|a| (a.saw, a.special)).unwrap_or_default()
}

pub fn set_revoked(base: &Path, list: &[String]) {
    if let Err(e) = edit_book(base, |b| b.revoked = list.to_vec()) {
        crate::log(&format!("addons.json не записан: {e}"));
    }
}

pub fn revoked(p: &Package) -> bool {
    read_book(&base()).revoked.contains(&p.sha256)
}

fn trust_of(book: &Book, p: &Package) -> Trust {
    if book.revoked.contains(&p.sha256) {
        return Trust::Revoked;
    }
    match book.allowed.get(&p.manifest.id) {
        Some(a) if a.sha256 == p.sha256 => Trust::Ok { catalog: a.catalog },
        Some(_) => Trust::Changed,
        None => Trust::New,
    }
}

pub fn verified(p: &Package) -> bool {
    match trust_of(&read_book(&base()), p) {
        Trust::Ok { catalog } => catalog || p.signed,
        _ => false,
    }
}

fn load(path: &Path) -> Result<Package, Bad> {
    let len = std::fs::metadata(path).map_err(|_| Bad::Read)?.len();
    if len > pkg::MAX_PACKAGE as u64 {
        return Err(Bad::TooBig);
    }
    pkg::parse(&std::fs::read(path).map_err(|_| Bad::Read)?, Some(VERSION))
}

fn load_cached(path: &Path) -> Option<Arc<Package>> {
    type Seen = HashMap<PathBuf, (SystemTime, u64, Option<Arc<Package>>)>;
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
    let m = std::fs::metadata(path).ok()?;
    let key = (m.modified().ok()?, m.len());
    let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    if let Some((t, l, p)) = map.get(path) {
        if (*t, *l) == key {
            return p.clone();
        }
    }
    let p = match load(path) {
        Ok(p) => Some(Arc::new(p)),
        Err(e) => {
            crate::log(&format!("дополнение {}: {e}", path.display()));
            None
        }
    };
    if map.len() > 200 {
        map.clear();
    }
    map.insert(path.to_path_buf(), (key.0, key.1, p.clone()));
    p
}

pub fn list() -> Vec<Addon> {
    list_in(&base())
}

fn list_in(base: &Path) -> Vec<Addon> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder(base)).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_package(p)).collect()).unwrap_or_default();
    files.sort();
    let book = read_book(base);
    let mut out: Vec<Addon> = Vec::new();
    for path in files {
        let a = match load_cached(&path) {
            Some(p) => Addon { id: p.manifest.id.clone(), name: p.manifest.name.clone(), trust: trust_of(&book, &p), pack: Some(p), path },
            None => {
                let id = stem_of(&path);
                Addon { name: book.allowed.get(&id).map(|a| a.name.clone()).unwrap_or_else(|| id.clone()), id, path, trust: Trust::Broken, pack: None }
            }
        };
        match out.iter_mut().find(|o| o.id == a.id) {
            Some(o) if !matches!(o.trust, Trust::Ok { .. }) && matches!(a.trust, Trust::Ok { .. }) => *o = a,
            Some(_) => {}
            None => out.push(a),
        }
    }
    out
}

pub fn find(id: &str) -> Option<Addon> {
    list().into_iter().find(|a| a.id == id)
}

pub fn runnable(id: &str) -> Option<Package> {
    runnable_in(&base(), id)
}

fn runnable_in(base: &Path, id: &str) -> Option<Package> {
    let a = list_in(base).into_iter().find(|a| a.id == id)?;
    let p = match load(&a.path) {
        Ok(p) => p,
        Err(e) => {
            crate::log(&format!("дополнение {id}: {e}"));
            return None;
        }
    };
    if p.manifest.id == id && matches!(trust_of(&read_book(base), &p), Trust::Ok { .. }) {
        return Some(p);
    }
    crate::log(&format!("дополнение {id}: файл не тот, что разрешили, не запущено"));
    None
}

#[derive(Clone, Debug)]
pub struct Offer {
    pub bytes: Vec<u8>,
    pub pack: Arc<Package>,
    pub catalog: bool,
}

pub fn inspect(path: &Path) -> Result<Offer, Bad> {
    if !is_package(path) {
        return Err(Bad::NotPackage("другое расширение".into()));
    }
    let len = std::fs::metadata(path).map_err(|_| Bad::Read)?.len();
    if len > pkg::MAX_PACKAGE as u64 {
        return Err(Bad::TooBig);
    }
    let bytes = std::fs::read(path).map_err(|_| Bad::Read)?;
    let pack = Arc::new(pkg::parse(&bytes, Some(VERSION))?);
    Ok(Offer { bytes, pack, catalog: false })
}

pub fn save(offer: &Offer, old: Option<&Path>) -> std::io::Result<PathBuf> {
    save_in(&base(), offer, old)
}

fn save_in(base: &Path, offer: &Offer, old: Option<&Path>) -> std::io::Result<PathBuf> {
    let dir = folder(base);
    let id = &offer.pack.manifest.id;
    let same = |p: &Path| old.is_some_and(|o| o == p);
    let mut dest = dir.join(format!("{id}.{}", pkg::EXT));
    let mut n = 2;
    while dest.exists() && !same(&dest) {
        dest = dir.join(format!("{id}-{n}.{}", pkg::EXT));
        n += 1;
    }
    crate::addon_vm::write_file(&dest, &offer.bytes)?;
    if let Some(o) = old.filter(|o| *o != dest) {
        let _ = std::fs::remove_file(o);
    }
    allow_in(base, &offer.pack, offer.catalog)?;
    Ok(dest)
}

pub fn remove(a: &Addon) -> std::io::Result<()> {
    remove_in(&base(), a)
}

fn remove_in(base: &Path, a: &Addon) -> std::io::Result<()> {
    match std::fs::remove_file(&a.path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    edit_book(base, |b| {
        b.allowed.remove(&a.id);
    })
}

#[cfg(test)]
pub fn sample(with: serde_json::Value, js: &str) -> Vec<u8> {
    sample_of(with, js, None)
}

#[cfg(test)]
pub fn sample_keyed(mut with: serde_json::Value, js: &str, key: u8) -> Vec<u8> {
    use base64::Engine;
    let sk = ed25519_dalek::SigningKey::from_bytes(&[key; 32]);
    with["author_key"] = base64::engine::general_purpose::STANDARD.encode(sk.verifying_key().to_bytes()).into();
    sample_of(with, js, Some(sk))
}

#[cfg(test)]
fn sample_of(with: serde_json::Value, js: &str, key: Option<ed25519_dalek::SigningKey>) -> Vec<u8> {
    let mut m = serde_json::json!({"format":1,"id":"sample","name":"Проба","description":"Проверка","version":"1.0","author":"Кто-то"});
    for (k, v) in with.as_object().unwrap() {
        m[k] = v.clone();
    }
    let mut icon = Vec::new();
    {
        let mut e = png::Encoder::new(&mut icon, 128, 128);
        e.set_color(png::ColorType::Grayscale);
        e.set_depth(png::BitDepth::Eight);
        e.write_header().unwrap().write_image_data(&[90u8; 128 * 128]).unwrap();
    }
    let m = m.to_string();
    let mut files: Vec<(&str, &[u8])> = vec![("manifest.json", m.as_bytes()), ("main.js", js.as_bytes()), ("icon.png", &icon)];
    let sig = key.map(|k| {
        use base64::Engine;
        use ed25519_dalek::Signer;
        base64::engine::general_purpose::STANDARD.encode(k.sign(&pkg::to_sign_key(&files)).to_bytes())
    });
    files.extend(sig.as_ref().map(|s| (pkg::KEY_SIG_FILE, s.as_bytes())));
    pkg::pack(&files).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp(name: &str) -> PathBuf {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp").join("addons-test").join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("addons")).unwrap();
        d
    }

    fn offer(with: serde_json::Value, js: &str) -> Offer {
        let bytes = sample(with, js);
        let pack = Arc::new(pkg::parse(&bytes, Some(VERSION)).unwrap());
        Offer { bytes, pack, catalog: false }
    }

    fn one(base: &Path) -> Trust {
        list_in(base)[0].trust
    }

    #[test]
    fn inspect_files() {
        let d = temp("inspect");
        let p = d.join("x.HYPERION");
        std::fs::write(&p, sample(json!({}), "1")).unwrap();
        assert_eq!(inspect(&p).unwrap().pack.manifest.id, "sample");
        let js = d.join("old.js");
        std::fs::write(&js, "// @id old\n").unwrap();
        assert!(matches!(inspect(&js), Err(Bad::NotPackage(_))));
        assert!(matches!(inspect(&d.join("nope.hyperion")), Err(Bad::Read)));
        std::fs::write(&p, vec![0u8; pkg::MAX_PACKAGE + 1]).unwrap();
        assert!(matches!(inspect(&p), Err(Bad::TooBig)));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn save_replace_remove() {
        let d = temp("save");
        let p = save_in(&d, &offer(json!({}), "1"), None).unwrap();
        assert_eq!(p, d.join("addons").join("sample.hyperion"));
        assert_eq!(one(&d), Trust::Ok { catalog: false });
        let other = d.join("addons").join("моё.hyperion");
        std::fs::rename(&p, &other).unwrap();
        let old = list_in(&d).remove(0);
        assert_eq!((old.path.as_path(), old.trust), (other.as_path(), Trust::Ok { catalog: false }));
        save_in(&d, &offer(json!({"version":"2.0"}), "1"), Some(&old.path)).unwrap();
        assert!(!other.exists());
        assert_eq!(list_in(&d)[0].pack.as_ref().unwrap().manifest.version, "2.0");
        std::fs::write(d.join("addons").join("x2.hyperion"), sample(json!({"id":"x"}), "1")).unwrap();
        let p = save_in(&d, &offer(json!({"id":"x2"}), "1"), None).unwrap();
        assert_eq!(p, d.join("addons").join("x2-2.hyperion"));
        assert_eq!(list_in(&d).iter().map(|a| a.id.clone()).collect::<Vec<_>>(), ["sample", "x2", "x"]);
        let a = list_in(&d).remove(0);
        remove_in(&d, &a).unwrap();
        remove_in(&d, &a).unwrap();
        assert!(!read_book(&d).allowed.contains_key("sample"));
        assert!(list_in(&d).iter().all(|a| a.id != "sample"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn author_kept() {
        let d = temp("author");
        let keyed = |k: u8| {
            let bytes = sample_keyed(json!({"version":"2.0"}), "1", k);
            Offer { pack: Arc::new(pkg::parse(&bytes, Some(VERSION)).unwrap()), bytes, catalog: false }
        };
        assert_eq!(other_author_in(&d, &keyed(3).pack), None);
        save_in(&d, &offer(json!({}), "1"), None).unwrap();
        assert_eq!(other_author_in(&d, &keyed(3).pack), None);
        let p = save_in(&d, &keyed(3), Some(&d.join("addons").join("sample.hyperion"))).unwrap();
        assert_eq!(read_book(&d).allowed["sample"].key, keyed(3).pack.manifest.author_key);
        assert_eq!(other_author_in(&d, &keyed(3).pack), None);
        assert_eq!(other_author_in(&d, &keyed(4).pack), Some(Other::Key));
        assert_eq!(other_author_in(&d, &offer(json!({}), "1").pack), Some(Other::Unsigned));
        std::fs::write(&p, b"PK").unwrap();
        assert_eq!(other_author_in(&d, &keyed(4).pack), Some(Other::Key));
        std::fs::remove_file(&p).unwrap();
        assert_eq!(other_author_in(&d, &keyed(4).pack), Some(Other::Key));
        save_in(&d, &keyed(4), None).unwrap();
        assert_eq!(other_author_in(&d, &keyed(3).pack), Some(Other::Key));
        remove_in(&d, &list_in(&d)[0]).unwrap();
        assert_eq!(other_author_in(&d, &keyed(3).pack), None);
        std::fs::write(d.join("addons.json"), r#"{"allowed":{"sample":{"sha256":"x","name":"y","catalog":true}},"seq":2}"#).unwrap();
        assert_eq!((other_author_in(&d, &keyed(3).pack), read_book(&d).seq), (None, 2));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn file_swapped() {
        let d = temp("swap");
        let good = offer(json!({}), "1");
        let p = save_in(&d, &good, None).unwrap();
        assert_eq!(runnable_in(&d, "sample").unwrap().main, "1");
        std::fs::write(&p, sample(json!({}), "2222")).unwrap();
        assert_eq!(one(&d), Trust::Changed);
        assert!(runnable_in(&d, "sample").is_none());
        std::fs::write(&p, &good.bytes).unwrap();
        assert!(runnable_in(&d, "sample").is_some());
        let t = std::fs::metadata(&p).unwrap().modified().unwrap();
        let _ = list_in(&d);
        let evil = sample(json!({}), "3");
        assert_eq!(evil.len(), good.bytes.len());
        std::fs::write(&p, &evil).unwrap();
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(t).unwrap();
        assert!(runnable_in(&d, "sample").is_none());
        let now = load(&p).unwrap();
        allow_in(&d, &now, false).unwrap();
        assert_eq!(runnable_in(&d, "sample").unwrap().main, "3");
        std::fs::write(&p, b"PK").unwrap();
        let a = list_in(&d).remove(0);
        assert_eq!((a.id.as_str(), a.name.as_str(), a.trust), ("sample", "Проба", Trust::Broken));
        std::fs::write(d.join("addons").join("b.hyperion"), sample(json!({"id":"b"}), "1")).unwrap();
        assert!(list_in(&d).iter().any(|a| a.id == "b" && a.trust == Trust::New));
        assert!(runnable_in(&d, "b").is_none());
        save_in(&d, &offer(json!({"id":"c"}), "1"), None).unwrap();
        std::fs::write(d.join("addons").join("a.hyperion"), sample(json!({"id":"c"}), "9")).unwrap();
        assert_eq!(runnable_in(&d, "c").unwrap().main, "1");
        let _ = std::fs::remove_dir_all(&d);
    }
}
