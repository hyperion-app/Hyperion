// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

pub struct Resp {
    pub code: u32,
    pub body: Vec<u8>,
}

pub fn request(method: &str, host: &str, path: &str, headers: &str, body: Option<&[u8]>) -> Result<Resp, String> {
    request_as("Hyperion", method, host, path, headers, body)
}

thread_local! {
    static SESSIONS: std::cell::RefCell<std::collections::HashMap<String, usize>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

fn session(agent: &str) -> Option<*mut core::ffi::c_void> {
    SESSIONS.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(&h) = m.get(agent) {
            return Some(h as *mut core::ffi::c_void);
        }
        let s = unsafe { WinHttpOpen(&HSTRING::from(agent), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0) };
        if s.is_null() {
            return None;
        }
        unsafe {
            let _ = WinHttpSetTimeouts(s, 5000, 8000, 10000, 15000);
        }
        m.insert(agent.to_string(), s as usize);
        Some(s)
    })
}

pub fn head(s: &str, n: usize) -> &str {
    if s.len() <= n {
        return s;
    }
    let mut i = n;
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    &s[..i]
}

pub fn request_as(agent: &str, method: &str, host: &str, path: &str, headers: &str, body: Option<&[u8]>) -> Result<Resp, String> {
    unsafe {
        let s = session(agent).ok_or("WinHttpOpen")?;
        let c = WinHttpConnect(s, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0);
        let r = if c.is_null() {
            std::ptr::null_mut()
        } else {
            WinHttpOpenRequest(c, &HSTRING::from(method), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE)
        };
        let res = (|| {
            if r.is_null() {
                return Err(format!("нет соединения с {host}"));
            }
            let wide: Vec<u16> = headers.encode_utf16().collect();
            let hdr = if wide.is_empty() { None } else { Some(wide.as_slice()) };
            let (ptr, len) = match body {
                Some(b) => (Some(b.as_ptr() as *const core::ffi::c_void), b.len() as u32),
                None => (None, 0),
            };
            WinHttpSendRequest(r, hdr, ptr, len, len, 0).map_err(|e| format!("send: {e}"))?;
            WinHttpReceiveResponse(r, std::ptr::null_mut()).map_err(|e| format!("recv: {e}"))?;
            let mut code: u32 = 0;
            let mut clen = 4u32;
            WinHttpQueryHeaders(r, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut code as *mut u32 as _), &mut clen, std::ptr::null_mut())
                .map_err(|e| format!("status: {e}"))?;
            let mut out = Vec::new();
            let mut buf = vec![0u8; 32 * 1024];
            loop {
                let mut n = 0u32;
                WinHttpReadData(r, buf.as_mut_ptr() as _, buf.len() as u32, &mut n).map_err(|e| format!("read: {e}"))?;
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&buf[..n as usize]);
                if out.len() > 16 * 1024 * 1024 {
                    return Err("слишком большой ответ".into());
                }
            }
            Ok(Resp { code, body: out })
        })();
        if !r.is_null() {
            let _ = WinHttpCloseHandle(r);
        }
        if !c.is_null() {
            let _ = WinHttpCloseHandle(c);
        }
        res
    }
}

pub fn split_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    Some((host.to_string(), path.to_string()))
}

pub fn get(url: &str) -> Option<Vec<u8>> {
    let (host, path) = split_url(url)?;
    let r = request("GET", &host, &path, "", None).ok()?;
    (r.code == 200).then_some(r.body)
}
