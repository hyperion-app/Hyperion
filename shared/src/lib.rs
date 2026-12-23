// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

#[cfg(feature = "addon")]
pub mod addon;
pub mod net;
pub mod pack;
#[cfg(feature = "addon")]
mod zip;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

macro_rules! releases_repo {
    () => {
        "hyperion-app/Hyperion"
    };
}
pub const RELEASES_REPO: &str = releases_repo!();
pub const RELEASES_URL: &str = concat!("https://github.com/", releases_repo!(), "/releases");

pub const ADDONS_REPO: &str = "hyperion-app/addons";

pub fn addons_url(file: &str) -> String {
    format!("https://raw.githubusercontent.com/{ADDONS_REPO}/main/{file}")
}

pub const ADDONS_TOPIC_URL: &str = "https://github.com/topics/hyperion-addon";

pub fn addons_file_url(file: &str) -> String {
    format!("https://github.com/{ADDONS_REPO}/releases/download/files/{file}")
}

pub fn addons_counts_url() -> String {
    format!("https://api.github.com/repos/{ADDONS_REPO}/releases/tags/files")
}

pub const BRAND: &str = "Hyperion";
pub const SETUP_ASSET: &str = "Hyperion-Setup.exe";
pub const MANIFEST_ASSET: &str = "manifest.json";
pub const SIG_ASSET: &str = "manifest.sig";

pub const EXE: &str = "Hyperion.exe";
pub const UNINSTALL_EXE: &str = "uninstall.exe";
pub const MARKER: &str = "hyperion-install.json";

pub const SHOW_PORT: u16 = 19230;
pub const PROJECT_URL: &str = "https://github.com/hyperion-app/Hyperion";
pub const ADDON_CMD: &str = "addon";
pub const EXIT_ALREADY_RUNNING: i32 = 7;

const PUBKEY_B64: &str = include_str!("../update_pubkey.txt");

pub fn updates_configured() -> bool {
    !PUBKEY_B64.trim().is_empty()
}

pub fn manifest_url() -> String {
    format!("{RELEASES_URL}/latest/download/{MANIFEST_ASSET}")
}

pub fn sig_url(version: &str) -> String {
    format!("{RELEASES_URL}/download/v{version}/{SIG_ASSET}")
}

pub fn setup_url(version: &str, name: &str) -> String {
    format!("{RELEASES_URL}/download/v{version}/{name}")
}

pub fn latest_setup_url() -> String {
    format!("{RELEASES_URL}/latest/download/{SETUP_ASSET}")
}

pub fn test_root() -> Option<PathBuf> {
    std::env::var_os("HYPERION_SETUP_TEST").filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn local_appdata() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
}

pub fn install_dir() -> PathBuf {
    programs().join(BRAND)
}

fn programs() -> PathBuf {
    match test_root() {
        Some(t) => t.join("Programs"),
        None => local_appdata().join("Programs"),
    }
}

pub mod legacy {
    pub const BRAND: &str = "Spotify Hyperion";
    pub const EXE: &str = "Spotify.exe";

    pub fn install_dir() -> std::path::PathBuf {
        super::programs().join(BRAND)
    }
}

pub fn data_dir() -> PathBuf {
    match test_root() {
        Some(t) => t.join("Data"),
        None => local_appdata().join("Hyperion"),
    }
}

pub fn update_dir() -> PathBuf {
    data_dir().join("update")
}

pub mod reg {
    use super::test_root;

    pub const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    pub const RUN_VALUE: &str = "Hyperion";
    pub const LEGACY_RUN_VALUE: &str = "Spotify Hyperion";
    pub const SPOTIFY_RUN_VALUE: &str = "Spotify";
    pub const SETTINGS_KEY: &str = "Software\\Hyperion";
    pub const LEGACY_SETTINGS_KEY: &str = "Software\\SpotifyHyperion";
    pub const BACKUP_VALUE: &str = "SpotifyRun";
    pub const SETTINGS_VALUES: &[&str] = &[BACKUP_VALUE, "Addons", "AddonsDev", "AddonsMoved", "Canvas", "Lang", "MuteAds", "ThemeFollow", "Volume"];
    pub const STARTUP_APPROVED_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";

    fn pick(real: &str, test: &str) -> String {
        if test_root().is_some() {
            format!("Software\\HyperionSetupTest\\{test}")
        } else {
            real.to_string()
        }
    }

    pub fn run_key() -> String {
        pick(RUN_KEY, "Run")
    }

    pub fn settings_key() -> String {
        pick(SETTINGS_KEY, "Settings")
    }

    pub fn legacy_settings_key() -> String {
        pick(LEGACY_SETTINGS_KEY, "Backup")
    }

    pub fn uninstall_key() -> String {
        pick("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\TerraMiner.Hyperion", "Uninstall\\TerraMiner.Hyperion")
    }

    pub fn plain_uninstall_key() -> String {
        pick("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Hyperion", "Uninstall\\Hyperion")
    }

    pub fn legacy_uninstall_key() -> String {
        pick("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\SpotifyHyperion", "Uninstall\\SpotifyHyperion")
    }

    pub const ADDON_PROGID: &str = "Hyperion.Addon";

    pub fn classes_key() -> String {
        pick("Software\\Classes", "Classes")
    }

    pub fn startup_approved_key() -> String {
        pick(STARTUP_APPROVED_KEY, "StartupApproved")
    }

    pub fn rename_value(path: &str, from: &str, to: &str) -> bool {
        use windows::core::HSTRING;
        use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
        use windows::Win32::System::Registry::*;
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), 0, KEY_READ | KEY_SET_VALUE, &mut key).is_err() {
                return false;
            }
            let (from, to) = (HSTRING::from(from), HSTRING::from(to));
            let mut kind = REG_VALUE_TYPE::default();
            let mut data = vec![0u8; 64 * 1024];
            let mut len = data.len() as u32;
            let mut ok = false;
            if RegQueryValueExW(key, &from, None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut len)) == ERROR_SUCCESS && RegQueryValueExW(key, &to, None, None, None, None) == ERROR_FILE_NOT_FOUND {
                data.truncate(len as usize);
                ok = RegSetValueExW(key, &to, 0, kind, Some(&data)).is_ok() && RegDeleteValueW(key, &from).is_ok();
            }
            let _ = RegCloseKey(key);
            ok
        }
    }

    pub fn exists(path: &str) -> bool {
        use windows::core::HSTRING;
        use windows::Win32::System::Registry::*;
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), 0, KEY_READ, &mut key).is_err() {
                return false;
            }
            let _ = RegCloseKey(key);
            true
        }
    }

    pub fn remove_values(path: &str, names: &[&str]) {
        use windows::core::HSTRING;
        use windows::Win32::System::Registry::*;
        unsafe {
            let mut key = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), 0, KEY_READ | KEY_SET_VALUE, &mut key).is_err() {
                return;
            }
            for n in names {
                let _ = RegDeleteValueW(key, &HSTRING::from(*n));
            }
            let (mut subkeys, mut values) = (0u32, 0u32);
            let info = RegQueryInfoKeyW(key, windows::core::PWSTR::null(), None, None, Some(&mut subkeys), None, None, Some(&mut values), None, None, None, None);
            let _ = RegCloseKey(key);
            if info.is_ok() && subkeys == 0 && values == 0 {
                let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(path));
            }
        }
    }

    pub fn copy_values(from: &str, to: &str, overwrite: bool) -> Option<(usize, usize)> {
        use windows::core::{HSTRING, PCWSTR, PWSTR};
        use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
        use windows::Win32::System::Registry::*;
        let mut vals: Vec<(Vec<u16>, u32, Vec<u8>)> = Vec::new();
        unsafe {
            let mut src = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(from), 0, KEY_READ, &mut src).is_err() {
                return None;
            }
            for i in 0.. {
                let mut name = vec![0u16; 16384];
                let mut nlen = name.len() as u32;
                let mut kind = 0u32;
                let mut data = vec![0u8; 64 * 1024];
                let mut dlen = data.len() as u32;
                let r = RegEnumValueW(src, i, PWSTR(name.as_mut_ptr()), &mut nlen, None, Some(&mut kind), Some(data.as_mut_ptr()), Some(&mut dlen));
                if r != ERROR_SUCCESS {
                    break;
                }
                name.truncate(nlen as usize);
                name.push(0);
                data.truncate(dlen as usize);
                vals.push((name, kind, data));
            }
            let _ = RegCloseKey(src);
            let mut dst = HKEY::default();
            if RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(to), 0, None, REG_OPTION_NON_VOLATILE, KEY_READ | KEY_SET_VALUE, None, &mut dst, None).is_err() {
                return Some((0, vals.len()));
            }
            let (mut n, mut bad) = (0, 0);
            for (name, kind, data) in &vals {
                let name = PCWSTR(name.as_ptr());
                let q = RegQueryValueExW(dst, name, None, None, None, None);
                if q == ERROR_SUCCESS && !overwrite {
                    continue;
                }
                if (q == ERROR_SUCCESS || q == ERROR_FILE_NOT_FOUND) && RegSetValueExW(dst, name, 0, REG_VALUE_TYPE(*kind), Some(data)).is_ok() {
                    n += 1;
                } else {
                    bad += 1;
                }
            }
            let _ = RegCloseKey(dst);
            Some((n, bad))
        }
    }

    pub const TEST_ROOT: &str = "Software\\HyperionSetupTest";
}

fn parts(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches('v').split('.').map(|x| x.parse().unwrap_or(0)).collect()
}

pub fn newer(a: &str, b: &str) -> bool {
    let (mut x, mut y) = (parts(a), parts(b));
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x > y
}

pub fn valid_version(v: &str) -> bool {
    !v.is_empty() && v.len() <= 32 && v.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

pub fn safe_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 100 && !n.starts_with('.') && n.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

pub fn write_synced(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::fs::File::create(path)?;
    f.write_all(data)?;
    f.sync_all()
}

pub fn save_file(path: &std::path::Path, data: &[u8], sync: bool) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".part");
    let tmp = PathBuf::from(tmp);
    let r = if sync { write_synced(&tmp, data) } else { std::fs::write(&tmp, data) };
    r.and_then(|_| std::fs::rename(&tmp, path)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    hex(&sha2::Sha256::digest(data))
}

pub fn sha256_file(path: &std::path::Path) -> std::io::Result<(String, u64)> {
    use sha2::Digest;
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf)?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((hex(&h.finalize()), n))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    pub setup: String,
    pub sha256: String,
    pub size: u64,
}

impl Manifest {
    fn check(&self) -> Result<(), String> {
        if !valid_version(&self.version) {
            return Err(format!("номер версии «{}»", self.version));
        }
        if !safe_name(&self.setup) {
            return Err(format!("имя установщика «{}»", self.setup));
        }
        if self.sha256.len() != 64 || !self.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("хеш установщика".into());
        }
        if self.size == 0 || self.size > 512 * 1024 * 1024 {
            return Err("размер установщика".into());
        }
        Ok(())
    }
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

pub fn verify_manifest(bytes: &[u8], sig_b64: &str) -> Result<Manifest, String> {
    verify_with(PUBKEY_B64, bytes, sig_b64)
}

pub fn verify_with(pubkey_b64: &str, bytes: &[u8], sig_b64: &str) -> Result<Manifest, String> {
    check_sig(pubkey_b64, bytes, sig_b64)?;
    let m: Manifest = serde_json::from_slice(bytes).map_err(|e| format!("манифест: {e}"))?;
    m.check()?;
    Ok(m)
}

fn check_sig(pubkey_b64: &str, bytes: &[u8], sig_b64: &str) -> Result<(), String> {
    use base64::Engine;
    let pk = b64().decode(pubkey_b64.trim()).map_err(|e| format!("ключ: {e}"))?;
    let pk: [u8; 32] = pk.try_into().map_err(|_| "ключ не 32 байта".to_string())?;
    let pk = ed25519_dalek::VerifyingKey::from_bytes(&pk).map_err(|e| format!("ключ: {e}"))?;
    let sig = b64().decode(sig_b64.trim()).map_err(|e| format!("подпись: {e}"))?;
    let sig: [u8; 64] = sig.try_into().map_err(|_| "подпись не 64 байта".to_string())?;
    pk.verify_strict(bytes, &ed25519_dalek::Signature::from_bytes(&sig)).map_err(|_| "подпись не сошлась".to_string())
}

pub fn pubkey_b64() -> &'static str {
    PUBKEY_B64.trim()
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Marker {
    pub version: String,
}

pub fn read_marker(dir: &std::path::Path) -> Option<Marker> {
    serde_json::from_slice(&std::fs::read(dir.join(MARKER)).ok()?).ok()
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct LastApply {
    pub from: String,
    pub to: String,
    pub ok: bool,
    #[serde(default)]
    pub error: String,
    #[serde(default = "yes")]
    pub started: bool,
}

fn yes() -> bool {
    true
}

pub fn bad_versions() -> Vec<String> {
    std::fs::read_to_string(update_dir().join("bad.txt")).unwrap_or_default().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer("0.1.10", "0.1.9"));
        assert!(newer("0.2.0", "0.1.99"));
        assert!(newer("1.0", "0.9.9"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("0.1.0", "0.1"));
        assert!(newer("v0.1.1", "0.1.0"));
        assert!(valid_version("0.1.12"));
        assert!(!valid_version("0.1.x"));
        assert!(!valid_version("../1"));
        assert!(safe_name("Hyperion-Setup.exe"));
        assert!(!safe_name("..\\a.exe"));
        assert!(!safe_name("a/b.exe"));
    }

    #[test]
    fn saved_whole() {
        let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("tmp").join("save-test");
        let _ = std::fs::remove_dir_all(&d);
        let p = d.join("папка").join("a.json");
        save_file(&p, b"1", true).unwrap();
        save_file(&p, b"22", false).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"22");
        assert_eq!(std::fs::read_dir(d.join("папка")).unwrap().count(), 1);
        std::fs::create_dir_all(d.join("b.json").join("x")).unwrap();
        assert!(save_file(&d.join("b.json"), b"1", true).is_err());
        assert!(!d.join("b.json.part").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn signature() {
        use base64::Engine;
        use ed25519_dalek::Signer;
        let sk = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
        let pk = b64().encode(sk.verifying_key().to_bytes());
        let m = Manifest { version: "0.2.0".into(), notes: "Новое".into(), setup: SETUP_ASSET.into(), sha256: "a".repeat(64), size: 10 };
        let bytes = serde_json::to_vec_pretty(&m).unwrap();
        let sig = b64().encode(sk.sign(&bytes).to_bytes());
        assert_eq!(verify_with(&pk, &bytes, &sig).unwrap(), m);
        let mut bad = bytes.clone();
        let i = bad.iter().position(|&b| b == b'2').unwrap();
        bad[i] = b'9';
        assert!(verify_with(&pk, &bad, &sig).is_err());
        let other = b64().encode(ed25519_dalek::SigningKey::from_bytes(&[8u8; 32]).verifying_key().to_bytes());
        assert!(verify_with(&other, &bytes, &sig).is_err());
        let m2 = Manifest { setup: "..\\x.exe".into(), ..m };
        let b2 = serde_json::to_vec(&m2).unwrap();
        let s2 = b64().encode(sk.sign(&b2).to_bytes());
        assert!(verify_with(&pk, &b2, &s2).is_err());
    }
}
