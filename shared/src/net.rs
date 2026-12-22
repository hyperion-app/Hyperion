// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

struct H(*mut core::ffi::c_void);

impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

enum Fail {
    Retry(String),
    Fatal(String),
}

impl Fail {
    fn text(self) -> String {
        match self {
            Fail::Retry(e) | Fail::Fatal(e) => e,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Hops {
    Auto,
    Manual,
}

enum Part<'a> {
    Head(u32, &'a str),
    Body(&'a [u8]),
}

fn request(url: &str, agent: &str, range_from: u64, recv: Duration, hops: Hops, on: &mut dyn FnMut(Part) -> Result<bool, Fail>) -> Result<(), Fail> {
    let rest = url.strip_prefix("https://").ok_or(Fail::Fatal("только https".into()))?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    unsafe {
        let s = H(WinHttpOpen(&HSTRING::from(agent), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if s.0.is_null() {
            return Err(Fail::Retry("WinHttpOpen".into()));
        }
        let _ = WinHttpSetTimeouts(s.0, 10_000, 15_000, 15_000, recv.as_millis().min(i32::MAX as u128) as i32);
        let c = H(WinHttpConnect(s.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0));
        if c.0.is_null() {
            return Err(Fail::Retry(format!("нет соединения с {host}")));
        }
        let r = H(WinHttpOpenRequest(c.0, &HSTRING::from("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE));
        if r.0.is_null() {
            return Err(Fail::Retry(format!("нет соединения с {host}")));
        }
        if hops == Hops::Manual {
            WinHttpSetOption(Some(r.0 as *const _), WINHTTP_OPTION_DISABLE_FEATURE, Some(&WINHTTP_DISABLE_REDIRECTS.to_le_bytes())).map_err(|e| Fail::Fatal(format!("переадресации: {e}")))?;
        }
        let headers: Vec<u16> = if range_from > 0 { format!("Range: bytes={range_from}-\r\n").encode_utf16().collect() } else { Vec::new() };
        WinHttpSendRequest(r.0, (!headers.is_empty()).then_some(&headers[..]), None, 0, 0, 0).map_err(|e| Fail::Retry(format!("нет связи с {host}: {e}")))?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).map_err(|e| Fail::Retry(format!("нет ответа от {host}: {e}")))?;
        let mut code: u32 = 0;
        let mut clen = 4u32;
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut code as *mut u32 as _), &mut clen, std::ptr::null_mut())
            .map_err(|e| Fail::Retry(format!("код ответа: {e}")))?;
        let mut cr = vec![0u16; 8192];
        let mut crlen = (cr.len() * 2) as u32;
        let which = if hops == Hops::Manual { WINHTTP_QUERY_LOCATION } else { WINHTTP_QUERY_CONTENT_RANGE };
        let range = match WinHttpQueryHeaders(r.0, which, PCWSTR::null(), Some(cr.as_mut_ptr() as _), &mut crlen, std::ptr::null_mut()) {
            Ok(()) => String::from_utf16_lossy(&cr[..(crlen as usize / 2).min(cr.len())]),
            Err(_) => String::new(),
        };
        if !on(Part::Head(code, &range))? {
            return Ok(());
        }
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut n = 0u32;
            WinHttpReadData(r.0, buf.as_mut_ptr() as _, buf.len() as u32, &mut n).map_err(|e| Fail::Retry(format!("обрыв связи: {e}")))?;
            if n == 0 {
                return Ok(());
            }
            on(Part::Body(&buf[..n as usize]))?;
        }
    }
}

pub fn fetch(url: &str, agent: &str, sink: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<u32, String> {
    let mut code = 0;
    request(url, agent, 0, Duration::from_secs(30), Hops::Auto, &mut |p| match p {
        Part::Head(c, _) => {
            code = c;
            Ok(c == 200)
        }
        Part::Body(b) => sink(b).map(|_| true).map_err(Fail::Fatal),
    })
    .map_err(Fail::text)?;
    Ok(code)
}

pub fn get_small(url: &str, agent: &str, max: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let code = fetch(url, agent, &mut |b| {
        out.extend_from_slice(b);
        if out.len() > max {
            return Err("ответ больше ожидаемого".into());
        }
        Ok(())
    })?;
    match code {
        200 => Ok(out),
        404 => Err("выпуск не найден (404)".into()),
        c => Err(format!("ответ {c}")),
    }
}

fn github_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = &rest[..rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len())];
    host == "github.com" || host.strip_suffix(".githubusercontent.com").is_some_and(|h| !h.is_empty() && h.bytes().all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c)))
}

pub fn get_github(url: &str, agent: &str, max: usize) -> Result<Vec<u8>, String> {
    let mut url = url.to_string();
    for _ in 0..6 {
        if !github_url(&url) {
            return Err("адрес не GitHub".into());
        }
        let (mut out, mut code, mut to) = (Vec::new(), 0, String::new());
        request(&url, agent, 0, Duration::from_secs(30), Hops::Manual, &mut |p| match p {
            Part::Head(c, l) => {
                (code, to) = (c, l.to_string());
                Ok(c == 200)
            }
            Part::Body(b) if out.len() + b.len() > max => Err(Fail::Fatal("ответ больше ожидаемого".into())),
            Part::Body(b) => {
                out.extend_from_slice(b);
                Ok(true)
            }
        })
        .map_err(Fail::text)?;
        match code {
            200 => return Ok(out),
            301 | 302 | 303 | 307 | 308 => url = if to.starts_with('/') && !to.starts_with("//") { format!("https://github.com{to}") } else { to },
            c => return Err(format!("ответ {c}")),
        }
    }
    Err("слишком много переадресаций".into())
}

pub struct Ask<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(String, String)],
    pub body: &'a [u8],
}

pub struct Answer {
    pub code: u32,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

fn home_net(host: &str) -> bool {
    use std::net::ToSocketAddrs;
    (host, 443u16).to_socket_addrs().is_ok_and(|mut a| a.any(|a| home_ip(a.ip())))
}

fn home_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr::{V4, V6};
    match ip {
        V4(a) => {
            let o = a.octets();
            a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified() || a.is_multicast() || a.is_broadcast() || o[0] == 0 || (o[0] == 100 && (64..128).contains(&o[1]))
        }
        V6(a) => match a.to_ipv4_mapped() {
            Some(v) => home_ip(V4(v)),
            None => a.is_loopback() || a.is_unspecified() || a.is_multicast() || (a.segments()[0] & 0xfe00) == 0xfc00 || (a.segments()[0] & 0xffc0) == 0xfe80,
        },
    }
}

pub fn exchange(a: &Ask, agent: &str, max: usize, total: Duration) -> Result<Answer, String> {
    let rest = a.url.strip_prefix("https://").ok_or("только https")?;
    let rest = &rest[..rest.find('#').unwrap_or(rest.len())];
    let (host, path) = match rest.find(['/', '?']) {
        Some(i) if rest[i..].starts_with('?') => (&rest[..i], format!("/{}", &rest[i..])),
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let till = Instant::now() + total;
    if home_net(host) {
        return Err(format!("нет связи с {host}"));
    }
    let step = |e: windows::core::Error| format!("нет связи с {host}: {e}");
    unsafe {
        let s = H(WinHttpOpen(&HSTRING::from(agent), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if s.0.is_null() {
            return Err("WinHttpOpen".into());
        }
        let ms = total.as_millis().min(i32::MAX as u128) as i32;
        let _ = WinHttpSetTimeouts(s.0, ms.min(10_000), ms.min(10_000), ms, ms);
        let c = H(WinHttpConnect(s.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0));
        if c.0.is_null() {
            return Err(format!("нет соединения с {host}"));
        }
        let r = H(WinHttpOpenRequest(c.0, &HSTRING::from(a.method), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE));
        if r.0.is_null() {
            return Err(format!("нет соединения с {host}"));
        }
        let off = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        WinHttpSetOption(Some(r.0 as *const _), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off.to_le_bytes())).map_err(step)?;
        let _ = WinHttpSetOption(Some(r.0 as *const _), WINHTTP_OPTION_DECOMPRESSION, Some(&3u32.to_le_bytes()));
        let head: Vec<u16> = a.headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect::<String>().encode_utf16().collect();
        let body = (!a.body.is_empty()).then_some(a.body.as_ptr() as *const core::ffi::c_void);
        WinHttpSendRequest(r.0, (!head.is_empty()).then_some(&head[..]), body, a.body.len() as u32, a.body.len() as u32, 0).map_err(step)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).map_err(step)?;
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut code as *mut u32 as _), &mut n, std::ptr::null_mut()).map_err(step)?;
        let mut raw = vec![0u16; 32 * 1024];
        let mut len = (raw.len() * 2) as u32;
        let text = match WinHttpQueryHeaders(r.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, PCWSTR::null(), Some(raw.as_mut_ptr() as _), &mut len, std::ptr::null_mut()) {
            Ok(()) => String::from_utf16_lossy(&raw[..(len as usize / 2).min(raw.len())]),
            Err(_) => return Err("заголовки ответа слишком большие".into()),
        };
        let headers = text.split("\r\n").skip(1).filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
        let mut out = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            if Instant::now() > till {
                return Err(format!("{host} отвечает слишком долго"));
            }
            let mut have = 0u32;
            WinHttpQueryDataAvailable(r.0, &mut have).map_err(step)?;
            let mut n = 0u32;
            if have > 0 {
                WinHttpReadData(r.0, buf.as_mut_ptr() as _, have.min(buf.len() as u32), &mut n).map_err(step)?;
            }
            if n == 0 {
                return Ok(Answer { code, headers, body: out });
            }
            if out.len() + n as usize > max {
                return Err("ответ слишком большой".into());
            }
            out.extend_from_slice(&buf[..n as usize]);
        }
    }
}

pub const STALL: Duration = Duration::from_secs(20);
const SLOW_MIN: u64 = 32 * 1024;
const SLOW_WINDOW: Duration = Duration::from_secs(30);

pub struct Opts {
    pub stall: Duration,
    pub pauses: Vec<Duration>,
    pub cut_at: Option<u64>,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { stall: STALL, pauses: [2, 5, 10, 20, 30].map(Duration::from_secs).to_vec(), cut_at: None }
    }
}

pub enum Step<'a> {
    Start(u64),
    Got(u64),
    Retry { got: u64, error: &'a str, wait: Duration },
}

pub fn download(url: &str, agent: &str, path: &std::path::Path, size: u64, opts: &Opts, ev: &mut dyn FnMut(Step)) -> Result<(), String> {
    use std::io::{Seek, SeekFrom, Write};
    let part = path.with_extension("part");
    let io = |e: std::io::Error| format!("{}: {e}", part.display());
    let mut got = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    let mut f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&part).map_err(io)?;
    if got > size {
        got = 0;
    }
    f.set_len(got).and_then(|_| f.seek(SeekFrom::Start(got))).map_err(io)?;
    let mut cut = opts.cut_at;
    let mut fails = 0usize;
    for _ in 0..500 {
        if got >= size {
            break;
        }
        let before = got;
        ev(Step::Start(got));
        let from = got;
        let mut win = (Instant::now(), got);
        let r = request(url, agent, from, opts.stall, Hops::Auto, &mut |p| match p {
            Part::Head(code, range) => match code {
                206 if from > 0 => {
                    if range.trim().starts_with(&format!("bytes {from}-")) {
                        Ok(true)
                    } else {
                        Err(Fail::Retry(format!("ответ не с того места: {range}")))
                    }
                }
                200 => {
                    if from > 0 {
                        f.set_len(0).and_then(|_| f.seek(SeekFrom::Start(0))).map_err(|e| Fail::Fatal(format!("запись: {e}")))?;
                        got = 0;
                    }
                    Ok(true)
                }
                404 => Err(Fail::Fatal("файл выпуска не найден (404)".into())),
                416 => {
                    f.set_len(0).and_then(|_| f.seek(SeekFrom::Start(0))).map_err(|e| Fail::Fatal(format!("запись: {e}")))?;
                    got = 0;
                    Err(Fail::Retry("ответ 416".into()))
                }
                c if c >= 500 || c == 429 || c == 408 => Err(Fail::Retry(format!("ответ {c}"))),
                c => Err(Fail::Fatal(format!("ответ {c}"))),
            },
            Part::Body(b) => {
                if got + b.len() as u64 > size {
                    return Err(Fail::Fatal("файл больше, чем указано в манифесте".into()));
                }
                f.write_all(b).map_err(|e| Fail::Fatal(format!("запись: {e}")))?;
                got += b.len() as u64;
                ev(Step::Got(got));
                if cut.is_some_and(|c| got >= c) {
                    cut = None;
                    return Err(Fail::Retry("обрыв для проверки".into()));
                }
                if win.0.elapsed() >= SLOW_WINDOW {
                    if got.saturating_sub(win.1) < SLOW_MIN {
                        return Err(Fail::Retry(format!("за {} с пришло {} байт", SLOW_WINDOW.as_secs(), got.saturating_sub(win.1))));
                    }
                    win = (Instant::now(), got);
                }
                Ok(true)
            }
        });
        let err = match r {
            Ok(()) if got == size => break,
            Ok(()) => format!("соединение закрылось на {got} из {size} байт"),
            Err(Fail::Fatal(e)) => {
                if e.contains("больше") {
                    drop(f);
                    let _ = std::fs::remove_file(&part);
                }
                return Err(e);
            }
            Err(Fail::Retry(e)) => e,
        };
        if got > before {
            fails = 0;
        } else {
            fails += 1;
        }
        if fails > opts.pauses.len() {
            return Err(err);
        }
        let wait = if fails == 0 { Duration::from_secs(1) } else { opts.pauses[fails - 1] };
        ev(Step::Retry { got, error: &err, wait });
        std::thread::sleep(wait);
    }
    if got != size {
        return Err(format!("скачано {got} из {size} байт"));
    }
    f.flush().map_err(io)?;
    drop(f);
    std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore]
    fn exchange_live() {
        let go = |url: &str, max: usize| super::exchange(&super::Ask { method: "GET", url, headers: &[("Accept".into(), "application/json".into())], body: b"" }, "Hyperion", max, super::Duration::from_secs(20));
        let a = go("https://api.github.com/repos/slint-ui/slint?a=1#b", 200_000).unwrap();
        assert!(a.code == 200 && a.body.starts_with(b"{") && a.headers.iter().any(|(k, _)| k == "content-type"), "{}", a.code);
        assert!(go("https://api.github.com/repos/slint-ui/slint", 100).is_err());
        let r = go("https://github.com/slint-ui/slint/releases/latest", 200_000).unwrap();
        assert!(r.code == 302 && r.headers.iter().any(|(k, _)| k == "location"));
        assert!(go("https://localtest.me/", 100).is_err_and(|e| e == "нет связи с localtest.me"));
    }

    #[test]
    fn home_addresses() {
        for a in ["127.0.0.1", "10.0.0.1", "192.168.1.1", "172.16.0.1", "169.254.1.1", "0.0.0.0", "100.64.0.1", "::1", "::ffff:192.168.0.1", "fe80::1", "fd00::1"] {
            assert!(super::home_ip(a.parse().unwrap()), "{a}");
        }
        for a in ["1.1.1.1", "198.18.0.7", "172.32.0.1", "100.128.0.1", "2606:4700::1111"] {
            assert!(!super::home_ip(a.parse().unwrap()), "{a}");
        }
    }

    #[test]
    fn only_github() {
        for u in ["https://github.com/a/b", "https://release-assets.githubusercontent.com/x?y=1", "https://objects.githubusercontent.com/x"] {
            assert!(super::github_url(u), "{u}");
        }
        for u in [
            "http://github.com/a",
            "https://evil.com/github.com/",
            "https://github.com.evil.com/",
            "https://github.com@evil.com/",
            "https://evil.com\\.githubusercontent.com/",
            "https://evil.com?.githubusercontent.com",
            "https://a@b.githubusercontent.com/",
            "https://.githubusercontent.com/",
            "https://github.com:8443/",
            "//github.com/",
            "",
        ] {
            assert!(!super::github_url(u), "{u}");
        }
        assert_eq!(super::get_github("https://example.com/", "Hyperion test", 1).unwrap_err(), "адрес не GitHub");
    }

    #[test]
    #[ignore]
    fn github_hops() {
        let at = |f: &str| format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{f}");
        assert!(!super::get_github(&at("SHA2-256SUMS"), "Hyperion test", 65536).unwrap().is_empty());
        assert_eq!(super::get_github(&at("SHA2-256SUMS"), "Hyperion test", 100).unwrap_err(), "ответ больше ожидаемого");
        assert_eq!(super::get_github(&at("none.json"), "Hyperion test", 100).unwrap_err(), "ответ 404");
    }

    #[test]
    #[ignore]
    fn github_redirect() {
        let url = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";
        match super::get_small(url, "Hyperion test", 65536) {
            Ok(b) => println!("200, {} байт: {}", b.len(), String::from_utf8_lossy(&b).trim()),
            Err(e) => println!("ошибка: {e}"),
        }
        let r = super::get_small(&crate::manifest_url(), "Hyperion test", 4096);
        println!("выпуски Hyperion: {r:?}");
    }
}
