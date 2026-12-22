// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::images::{self, Rgba};
use crate::tr;
use std::collections::{HashMap, HashSet};

pub const NAME_MAX: usize = 100;
pub const DESC_MAX: usize = 300;
const FILE_MAX: u64 = 10 * 1024 * 1024;
const IMG_MIN: u32 = 300;
const IMG_MAX: u32 = 10_000;

#[derive(Default)]
pub struct EdSt {
    pub uri: String,
    pub name0: String,
    pub desc0: String,
    pub path: String,
    pub wait: Option<(String, bool)>,
    pub own: HashSet<String>,
    pub local: HashMap<String, String>,
}

pub fn clean_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(tr!("Введите название плейлиста"));
    }
    if n.chars().count() > NAME_MAX {
        return Err(tr!("Сократите название до 100 знаков"));
    }
    Ok(n.to_string())
}

pub fn clean_desc(desc: &str) -> Result<String, String> {
    let d: String = desc.replace("\r\n", " ").chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let d = d.trim().to_string();
    if d.chars().count() > DESC_MAX {
        return Err(tr!("Сократите описание до 300 знаков"));
    }
    let low = d.to_lowercase();
    if low.contains("<b") || low.contains("<i") {
        return Err(tr!("Уберите из описания теги <b> и <i>"));
    }
    Ok(d)
}

pub fn update_args(uri: &str, name: Option<&str>, desc: Option<&str>, image: Option<&str>) -> Vec<String> {
    let mut a = vec!["playlist".to_string(), "update".into(), uri.into()];
    if let Some(n) = name {
        a.extend(["--name".into(), n.into()]);
    }
    if let Some(d) = desc {
        a.extend(["--description".into(), d.into()]);
    }
    if let Some(p) = image {
        a.extend(["--image-file".into(), p.into()]);
    }
    a
}

pub fn image_dims(b: &[u8]) -> Option<(u32, u32)> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") && b.len() >= 24 && &b[12..16] == b"IHDR" {
        let be = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        return Some((be(16), be(20)));
    }
    if !b.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut i = 2;
    while i + 4 <= b.len() {
        if b[i] != 0xff {
            i += 1;
            continue;
        }
        let m = b[i + 1];
        if m == 0xff || m == 0x01 || (0xd0..=0xd9).contains(&m) {
            i += if m == 0xff { 1 } else { 2 };
            continue;
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if (0xc0..=0xcf).contains(&m) && !matches!(m, 0xc4 | 0xc8 | 0xcc) {
            if i + 9 > b.len() {
                return None;
            }
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
            return Some((w, h));
        }
        i += 2 + len;
    }
    None
}

pub fn check_image(path: &str, b: &[u8]) -> Result<(u32, u32), String> {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "png") {
        return Err(tr!("Выберите картинку JPG или PNG"));
    }
    if b.len() as u64 > FILE_MAX {
        return Err(tr!("Картинка больше 10 МБ, выберите файл поменьше"));
    }
    let Some((w, h)) = image_dims(b) else { return Err(tr!("Выберите картинку JPG или PNG")) };
    if w < IMG_MIN || h < IMG_MIN {
        return Err(tr!("Картинка меньше 300 на 300 точек, выберите побольше"));
    }
    if w > IMG_MAX || h > IMG_MAX {
        return Err(tr!("Картинка больше 10 000 на 10 000 точек, выберите поменьше"));
    }
    Ok((w, h))
}

fn load(path: &str, px: u32) -> Result<Rgba, String> {
    if std::fs::metadata(path).map(|m| m.len() > FILE_MAX).unwrap_or(false) {
        return Err(tr!("Картинка больше 10 МБ, выберите файл поменьше"));
    }
    let b = std::fs::read(path).map_err(|_| tr!("Не удалось открыть файл"))?;
    check_image(path, &b)?;
    let img = images::decode(&b).ok_or_else(|| tr!("Не удалось открыть картинку, выберите другой файл JPG или PNG"))?;
    Ok(images::fit_square(img, px))
}

pub fn pick(owner: isize, px: u32, done: impl FnOnce(String, Result<Rgba, String>) + Send + 'static) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static OPEN: AtomicBool = AtomicBool::new(false);
    if OPEN.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let path = open_dialog(owner);
        OPEN.store(false, Ordering::SeqCst);
        let Some(path) = path else { return };
        let r = load(&path, px);
        done(path, r);
    });
}

fn open_dialog(owner: isize) -> Option<String> {
    open_file(owner, &tr!("Картинки JPG и PNG"), "*.jpg;*.jpeg;*.png", &tr!("Выбрать фото"))
}

pub fn open_file(owner: isize, kinds: &str, spec: &str, title: &str) -> Option<String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH};
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let r = (|| -> windows::core::Result<String> {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let kinds = windows::core::HSTRING::from(kinds);
            let spec = windows::core::HSTRING::from(spec);
            let title = windows::core::HSTRING::from(title);
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: windows::core::PCWSTR(kinds.as_ptr()), pszSpec: windows::core::PCWSTR(spec.as_ptr()) }])?;
            d.SetTitle(&title)?;
            d.SetOptions(d.GetOptions()? | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)?;
            d.Show(HWND(owner as _))?;
            let p = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = p.to_string();
            CoTaskMemFree(Some(p.0 as _));
            Ok(s?)
        })();
        if init {
            CoUninitialize();
        }
        match r {
            Ok(s) => Some(s),
            Err(e) => {
                if e.code().0 as u32 != 0x800704C7 {
                    crate::log(&format!("выбор файла: {e}"));
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_only_changed() {
        assert_eq!(update_args("spotify:playlist:x", Some("Ночной фонк"), None, None), ["playlist", "update", "spotify:playlist:x", "--name", "Ночной фонк"]);
        assert_eq!(update_args("spotify:playlist:x", None, Some("Бас \"для\" дороги"), None), ["playlist", "update", "spotify:playlist:x", "--description", "Бас \"для\" дороги"]);
        assert_eq!(
            update_args("spotify:playlist:x", Some("A"), Some(""), Some(r"C:\Users\Я\cover 1.jpg")),
            ["playlist", "update", "spotify:playlist:x", "--name", "A", "--description", "", "--image-file", r"C:\Users\Я\cover 1.jpg"]
        );
        assert_eq!(update_args("spotify:playlist:x", None, None, None), ["playlist", "update", "spotify:playlist:x"]);
    }

    #[test]
    fn name_rules() {
        assert_eq!(clean_name("  Ночь  "), Ok("Ночь".to_string()));
        assert!(clean_name("   ").is_err());
        assert!(clean_name("").is_err());
        assert!(clean_name(&"я".repeat(100)).is_ok());
        assert!(clean_name(&"я".repeat(101)).is_err());
    }

    #[test]
    fn desc_rules() {
        assert_eq!(clean_desc("строка\r\nвторая\nтретья\tконец"), Ok("строка вторая третья конец".to_string()));
        assert_eq!(clean_desc(""), Ok(String::new()));
        assert!(clean_desc(&"ж".repeat(300)).is_ok());
        assert!(clean_desc(&"ж".repeat(301)).is_err());
        assert!(clean_desc("очень <B>громко</B>").is_err());
        assert!(clean_desc("<i>тихо").is_err());
        assert_eq!(clean_desc("3 < 5 и <3"), Ok("3 < 5 и <3".to_string()));
    }

    #[test]
    fn dims_png_jpeg() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(640u32.to_be_bytes());
        png.extend(480u32.to_be_bytes());
        png.extend([8, 6, 0, 0, 0]);
        assert_eq!(image_dims(&png), Some((640, 480)));
        let mut jpg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 16];
        jpg.extend([0u8; 14]);
        jpg.extend([0xff, 0xc0, 0, 17, 8, 0x01, 0x2c, 0x04, 0xb0, 3]);
        jpg.extend([0u8; 12]);
        assert_eq!(image_dims(&jpg), Some((1200, 300)));
        assert_eq!(image_dims(b"GIF89a"), None);
    }

    #[test]
    fn image_rules() {
        let png = |w: u32, h: u32| {
            let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
            b.extend(w.to_be_bytes());
            b.extend(h.to_be_bytes());
            b
        };
        assert_eq!(check_image("a.PNG", &png(300, 300)), Ok((300, 300)));
        assert!(check_image("a.png", &png(299, 640)).is_err());
        assert!(check_image("a.png", &png(10_001, 640)).is_err());
        assert!(check_image("a.gif", &png(640, 640)).is_err());
        assert!(check_image("a.jpg", b"not an image").is_err());
    }
}
