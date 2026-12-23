// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};

pub fn reg_get(path: &str, name: &str) -> Option<String> {
    use windows::Win32::System::Registry::*;
    unsafe {
        let mut buf = vec![0u16; 2048];
        let mut size = (buf.len() * 2) as u32;
        let r = RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size));
        if r.is_err() {
            return None;
        }
        let n = (size as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..n]))
    }
}

fn reg_open(path: &str) -> Option<windows::Win32::System::Registry::HKEY> {
    use windows::Win32::System::Registry::*;
    unsafe {
        let mut key = HKEY::default();
        RegCreateKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), 0, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut key, None).ok().ok()?;
        Some(key)
    }
}

pub fn reg_set(path: &str, name: &str, value: &str) -> bool {
    use windows::Win32::System::Registry::*;
    let Some(key) = reg_open(path) else { return false };
    unsafe {
        let w: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2);
        let ok = RegSetValueExW(key, &HSTRING::from(name), 0, REG_SZ, Some(bytes)).is_ok();
        let _ = RegCloseKey(key);
        ok
    }
}

pub fn reg_set_dword(path: &str, name: &str, value: u32) -> bool {
    use windows::Win32::System::Registry::*;
    let Some(key) = reg_open(path) else { return false };
    unsafe {
        let ok = RegSetValueExW(key, &HSTRING::from(name), 0, REG_DWORD, Some(&value.to_le_bytes())).is_ok();
        let _ = RegCloseKey(key);
        ok
    }
}

pub fn reg_delete_value(path: &str, name: &str) {
    use windows::Win32::System::Registry::*;
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(path), 0, KEY_SET_VALUE, &mut key).is_ok() {
            let _ = RegDeleteValueW(key, &HSTRING::from(name));
            let _ = RegCloseKey(key);
        }
    }
}

pub fn reg_delete_tree(path: &str) {
    use windows::Win32::System::Registry::*;
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(path));
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(path));
    }
}

pub struct Proc {
    pub pid: u32,
    pub path: String,
}

fn image_path(pid: u32) -> Option<String> {
    use windows::Win32::System::Threading::*;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..n as usize]))
    }
}

pub fn procs_at(exe: &Path) -> Vec<Proc> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let want = exe.display().to_string().to_lowercase();
    let name = exe.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let me = std::process::id();
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut e).is_ok() {
            loop {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let n = String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase();
                if n == name && e.th32ProcessID != me {
                    if let Some(p) = image_path(e.th32ProcessID) {
                        if p.to_lowercase() == want {
                            out.push(Proc { pid: e.th32ProcessID, path: p });
                        }
                    }
                }
                if Process32NextW(snap, &mut e).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    out
}

pub fn wait_exit(pid: u32, timeout: Duration) -> bool {
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    use windows::Win32::System::Threading::*;
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
        let r = WaitForSingleObject(h, timeout.as_millis() as u32);
        let _ = CloseHandle(h);
        r == WAIT_OBJECT_0
    }
}

pub fn terminate(pid: u32) {
    use windows::Win32::System::Threading::*;
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(h, 1);
            let _ = CloseHandle(h);
        }
    }
}

pub struct Child {
    h: HANDLE,
    pub pid: u32,
}

impl Child {
    pub fn from(c: &std::process::Child) -> Option<Child> {
        use windows::Win32::System::Threading::*;
        let pid = c.id();
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, false, pid) }.ok()?;
        Some(Child { h, pid })
    }

    pub fn exit_code(&self) -> Option<u32> {
        use windows::Win32::System::Threading::GetExitCodeProcess;
        let mut code = 0u32;
        unsafe {
            GetExitCodeProcess(self.h, &mut code).ok()?;
        }
        (code != 259).then_some(code)
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.h);
        }
    }
}

pub fn spawn(exe: &Path, args: &[String]) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    match std::process::Command::new(exe).args(args).current_dir(&dir).creation_flags(CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW).spawn() {
        Ok(c) => Ok(c),
        Err(_) => std::process::Command::new(exe).args(args).current_dir(&dir).creation_flags(CREATE_NO_WINDOW).spawn(),
    }
}

pub struct Mutex(HANDLE);

impl Drop for Mutex {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::System::Threading::ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn lock(wait: Duration) -> Option<Mutex> {
    use windows::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::*;
    let name = match hyperion_shared::test_root() {
        Some(_) => "Local\\HyperionSetupTest",
        None => "Local\\HyperionSetup",
    };
    unsafe {
        let h = CreateMutexW(None, false, &HSTRING::from(name)).ok()?;
        let r = WaitForSingleObject(h, wait.as_millis() as u32);
        if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
            Some(Mutex(h))
        } else {
            let _ = CloseHandle(h);
            None
        }
    }
}

fn known_folder(id: &windows::core::GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

pub fn start_menu_dir() -> PathBuf {
    match hyperion_shared::test_root() {
        Some(t) => t.join("StartMenu"),
        None => known_folder(&windows::Win32::UI::Shell::FOLDERID_Programs).unwrap_or_default(),
    }
}

pub fn desktop_dir() -> PathBuf {
    match hyperion_shared::test_root() {
        Some(t) => t.join("Desktop"),
        None => known_folder(&windows::Win32::UI::Shell::FOLDERID_Desktop).unwrap_or_default(),
    }
}

pub fn links(name: &str) -> [PathBuf; 2] {
    let file = format!("{name}.lnk");
    [start_menu_dir().join(&file), desktop_dir().join(&file)]
}

pub fn temp_dir() -> PathBuf {
    match hyperion_shared::test_root() {
        Some(t) => t.join("Temp"),
        None => std::env::temp_dir(),
    }
}

pub fn com_init() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

pub fn make_link(link: &Path, exe: &Path, desc: &str) -> Result<(), String> {
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    if let Some(d) = link.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| format!("ярлык: {e}"))?;
        sl.SetPath(&HSTRING::from(exe.as_os_str())).map_err(|e| format!("ярлык: {e}"))?;
        if let Some(d) = exe.parent() {
            let _ = sl.SetWorkingDirectory(&HSTRING::from(d.as_os_str()));
        }
        let _ = sl.SetDescription(&HSTRING::from(desc));
        let _ = sl.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0);
        let pf: IPersistFile = sl.cast().map_err(|e| format!("ярлык: {e}"))?;
        pf.Save(&HSTRING::from(link.as_os_str()), true).map_err(|e| format!("ярлык {}: {e}", link.display()))?;
    }
    Ok(())
}

fn load_link(link: &Path, write: bool) -> Option<(windows::Win32::UI::Shell::IShellLinkW, windows::Win32::System::Com::IPersistFile)> {
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ, STGM_READWRITE};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = sl.cast().ok()?;
        pf.Load(&HSTRING::from(link.as_os_str()), if write { STGM_READWRITE } else { STGM_READ }).ok()?;
        Some((sl, pf))
    }
}

pub fn link_target(link: &Path) -> Option<PathBuf> {
    let (sl, _pf) = load_link(link, false)?;
    let mut buf = vec![0u16; 1024];
    unsafe { sl.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()? };
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    (n > 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

pub fn retarget_link(link: &Path, exe: &Path) -> Result<(), String> {
    let (sl, pf) = load_link(link, true).ok_or_else(|| format!("ярлык {}: не открылся", link.display()))?;
    unsafe {
        sl.SetPath(&HSTRING::from(exe.as_os_str())).map_err(|e| format!("ярлык: {e}"))?;
        if let Some(d) = exe.parent() {
            let _ = sl.SetWorkingDirectory(&HSTRING::from(d.as_os_str()));
        }
        let _ = sl.SetIconLocation(&HSTRING::from(exe.as_os_str()), 0);
        pf.Save(&HSTRING::from(link.as_os_str()), true).map_err(|e| format!("ярлык {}: {e}", link.display()))?;
    }
    Ok(())
}

pub fn pinned_links() -> Vec<PathBuf> {
    let base = match hyperion_shared::test_root() {
        Some(t) => t.join("Pinned"),
        None => PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Microsoft").join("Internet Explorer").join("Quick Launch").join("User Pinned"),
    };
    let lnks = |d: &Path| -> Vec<PathBuf> { std::fs::read_dir(d).map(|r| r.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"))).collect()).unwrap_or_default() };
    let mut out = lnks(&base.join("TaskBar"));
    if let Ok(r) = std::fs::read_dir(base.join("ImplicitAppShortcuts")) {
        for e in r.flatten().filter(|e| e.path().is_dir()) {
            out.extend(lnks(&e.path()));
        }
    }
    out
}

pub fn assoc_changed() {
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

pub fn open_url(url: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    unsafe {
        ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn with_ext(p: &Path, ext: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(ext);
    PathBuf::from(s)
}

fn move_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
    unsafe { MoveFileExW(&HSTRING::from(from.as_os_str()), &HSTRING::from(to.as_os_str()), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) }.map_err(|e| std::io::Error::other(e.to_string()))
}

fn retry<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let end = Instant::now() + Duration::from_secs(6);
    loop {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) if Instant::now() > end => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(250)),
        }
    }
}

pub fn stage(target: &Path, data: &[u8]) -> Result<(), String> {
    let new = with_ext(target, ".new");
    hyperion_shared::write_synced(&new, data).map_err(|e| {
        let _ = std::fs::remove_file(&new);
        format!("{}: {e}", new.display())
    })
}

pub fn unstage(target: &Path) {
    let _ = std::fs::remove_file(with_ext(target, ".new"));
}

pub fn keep_prev(target: &Path) -> Result<(), String> {
    if !target.exists() {
        return Ok(());
    }
    let prev = with_ext(target, ".prev");
    retry(|| std::fs::copy(target, &prev)).map(|_| ()).map_err(|e| format!("{}: {e}", prev.display()))
}

pub fn put_staged(target: &Path) -> Result<(), String> {
    let new = with_ext(target, ".new");
    let r = retry(|| move_replace(&new, target));
    if r.is_err() && target.exists() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let aside = with_ext(target, &format!(".old{stamp}"));
        if std::fs::rename(target, &aside).is_ok() {
            if retry(|| move_replace(&new, target)).is_ok() {
                return Ok(());
            }
            let _ = std::fs::rename(&aside, target);
        }
    }
    r.map_err(|e| {
        let _ = std::fs::remove_file(&new);
        format!("{}: {e}", target.display())
    })
}

pub fn restore_prev(target: &Path) -> Result<(), String> {
    let prev = with_ext(target, ".prev");
    if !prev.exists() {
        return Err("нет копии прежней версии".into());
    }
    let data = retry(|| std::fs::read(&prev)).map_err(|e| format!("{}: {e}", prev.display()))?;
    if stage(target, &data).is_ok() {
        return put_staged(target);
    }
    retry(|| move_replace(&prev, target)).map_err(|e| format!("{}: {e}", target.display()))
}

pub fn cleanup_old(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.contains(".exe.old") || n.ends_with(".exe.new") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

pub fn delete_self_later() {
    if hyperion_shared::test_root().is_some() {
        return;
    }
    let Ok(me) = std::env::current_exe() else { return };
    let sys = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new(sys.join("System32").join("cmd.exe")).raw_arg(delete_line(&me)).current_dir(&sys).creation_flags(CREATE_NO_WINDOW).spawn();
}

fn delete_line(me: &Path) -> String {
    format!("/d /c ping -n 4 127.0.0.1 >nul & del /f /q \"{}\"", me.display())
}

pub fn style_window(hwnd: HWND) {
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let on: i32 = 1;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &on as *const i32 as *const _, 4);
        let Ok(inst) = GetModuleHandleW(None) else { return };
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96);
        for (which, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            let px = windows::Win32::UI::HiDpi::GetSystemMetricsForDpi(metric, dpi);
            if let Ok(h) = LoadImageW(inst, PCWSTR(1 as *const u16), IMAGE_ICON, px, px, LR_DEFAULTCOLOR) {
                SendMessageW(hwnd, WM_SETICON, windows::Win32::Foundation::WPARAM(which as usize), windows::Win32::Foundation::LPARAM(h.0 as isize));
            }
        }
    }
}

pub fn allow_foreground() {
    use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn deletes_itself() {
        let p = std::path::Path::new(r"D:\Имя Фамилия\Temp\HyperionUninstall-1.exe");
        assert_eq!(super::delete_line(p), r#"/d /c ping -n 4 127.0.0.1 >nul & del /f /q "D:\Имя Фамилия\Temp\HyperionUninstall-1.exe""#);
    }
}
