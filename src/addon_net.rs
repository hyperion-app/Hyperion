// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use hyperion_shared::addon::{url_host, Manifest};
use hyperion_shared::net::{exchange, Answer, Ask};
use serde_json::{json, Value};
use std::time::Duration;

const AGENT: &str = concat!("Hyperion/", env!("CARGO_PKG_VERSION"), " (add-on)");
const MAX_BODY: usize = 256 * 1024;
const MAX_ANSWER: usize = 1024 * 1024;
pub const MAX_ASK: usize = 2 * 1024 * 1024;
const MAX_HEADERS: usize = 30;
const TOTAL: Duration = Duration::from_secs(30);
const HOPS: usize = 5;

#[derive(Debug, PartialEq, Clone)]
pub struct Req {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

fn header_ok(k: &str, v: &str) -> bool {
    let l = k.to_ascii_lowercase();
    let own = ["host", "cookie", "cookie2", "content-length", "transfer-encoding", "connection", "keep-alive", "upgrade", "te", "trailer", "expect", "user-agent", "accept-encoding", "via", "date"].contains(&l.as_str());
    let name = !k.is_empty() && k.len() <= 100 && k.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c));
    name && !own && !l.starts_with("proxy-") && !l.starts_with("sec-") && v.len() <= 4096 && v.chars().all(|c| c == ' ' || c.is_ascii_graphic())
}

fn host_of(m: &Manifest, url: &str) -> Result<String, String> {
    let h = url_host(url).ok_or("адрес запроса: нужен https:// без порта и пароля")?;
    if !m.hosts.contains(&h) {
        return Err(format!("сервера {h} нет в hosts"));
    }
    Ok(h)
}

fn ascii_url(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.trim().chars() {
        if c == ' ' || !c.is_ascii() {
            c.encode_utf8(&mut [0; 4]).bytes().for_each(|b| out.push_str(&format!("%{b:02X}")));
        } else {
            out.push(c);
        }
    }
    out
}

fn next_url(from: &str, host: &str, to: &str) -> String {
    let to = ascii_url(to);
    let to = to.split('#').next().unwrap_or_default();
    if to.contains("://") || to.starts_with("//") {
        let full = if to.starts_with("//") { format!("https:{to}") } else { to.to_string() };
        return match full.split_once(":443") {
            Some((a, b)) if a.starts_with("https://") && !a[8..].contains(['/', '?']) && (b.is_empty() || b.starts_with(['/', '?'])) => format!("{a}{b}"),
            _ => full,
        };
    }
    let path = from.strip_prefix("https://").and_then(|r| r.find('/').map(|i| &r[i..])).unwrap_or("/");
    let path = path.split(['?', '#']).next().unwrap_or("/");
    let (rel, query) = to.split_at(to.find('?').unwrap_or(to.len()));
    let joined = if rel.is_empty() { path.to_string() } else if rel.starts_with('/') { rel.to_string() } else { format!("{}{rel}", &path[..path.rfind('/').map_or(0, |i| i + 1)]) };
    let mut parts: Vec<&str> = Vec::new();
    for p in joined.split('/').skip(1) {
        match p {
            ".." => drop(parts.pop()),
            "." => {}
            p => parts.push(p),
        }
    }
    if joined.ends_with("/..") || joined.ends_with("/.") {
        parts.push("");
    }
    format!("https://{host}/{}{query}", parts.join("/"))
}

pub fn parse(m: &Manifest, v: &Value) -> Result<Req, String> {
    let url = ascii_url(v["url"].as_str().unwrap_or_default());
    host_of(m, &url)?;
    let method = v["method"].as_str().unwrap_or("GET").to_ascii_uppercase();
    if !["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"].contains(&method.as_str()) {
        return Err("способ запроса".into());
    }
    let mut headers = Vec::new();
    for (k, x) in v["headers"].as_object().into_iter().flatten() {
        let x = x.as_str().unwrap_or_default();
        if !header_ok(k, x) || headers.len() >= MAX_HEADERS {
            return Err(format!("заголовок {}", k.chars().filter(char::is_ascii_graphic).take(60).collect::<String>()));
        }
        headers.push((k.clone(), x.to_string()));
    }
    let body = v["body"].as_str().unwrap_or_default().to_string();
    if body.len() > MAX_BODY {
        return Err("слишком большое тело запроса".into());
    }
    if !body.is_empty() && matches!(method.as_str(), "GET" | "HEAD") {
        return Err(format!("у {method} не бывает тела"));
    }
    Ok(Req { method, url, headers, body })
}

type Send<'a> = &'a dyn Fn(&Ask) -> Result<Answer, String>;

pub fn run(m: &Manifest, r: Req) -> Result<Value, String> {
    run_with(m, r, &|a| exchange(a, AGENT, MAX_ANSWER, TOTAL))
}

fn run_with(m: &Manifest, mut r: Req, send: Send) -> Result<Value, String> {
    for _ in 0..=HOPS {
        let host = host_of(m, &r.url)?;
        let a = send(&Ask { method: &r.method, url: &r.url, headers: &r.headers, body: r.body.as_bytes() })?;
        let to = a.headers.iter().find(|(k, _)| k == "location").map(|(_, v)| v.clone());
        let Some(to) = to.filter(|_| matches!(a.code, 301 | 302 | 303 | 307 | 308)) else {
            let headers: serde_json::Map<String, Value> = a.headers.into_iter().filter(|(k, _)| k != "set-cookie").map(|(k, v)| (k, v.into())).collect();
            return Ok(json!({ "status": a.code, "headers": headers, "body": String::from_utf8_lossy(&a.body), "url": r.url }));
        };
        r.url = next_url(&r.url, &host, &to);
        if host_of(m, &r.url)? != host {
            r.headers.retain(|(k, _)| ["accept", "accept-language", "content-type"].contains(&k.to_ascii_lowercase().as_str()));
        }
        if a.code <= 303 && r.method != "HEAD" {
            r.method = "GET".into();
            r.body.clear();
            r.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
        }
    }
    Err("слишком много переадресаций".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn man() -> Manifest {
        Manifest { hosts: vec!["api.site.com".into(), "b.site.com".into()], ..Manifest::default() }
    }

    #[test]
    fn requests_checked() {
        let m = man();
        let ok = |v: Value| parse(&m, &v);
        let r = ok(json!({"url":"https://API.site.com/x?a=1","method":"post","headers":{"Authorization":"Bearer 1"},"body":"да"})).unwrap();
        assert_eq!((r.method.as_str(), r.body.as_str(), r.headers.len()), ("POST", "да", 1));
        for u in [
            "http://api.site.com/",
            "https://evil.com/",
            "https://api.site.com.evil.com/",
            "https://api.site.com@evil.com/",
            "https://evil.com#api.site.com",
            "https://evil.com\\@api.site.com/",
            "https://api.site.com:8443/",
            "https://api.site.com\\.evil.com",
            "https:api.site.com",
            "//api.site.com",
            "https://\u{430}pi.site.com/",
            "https://127.0.0.1/",
            "file:///c:/x",
            "",
        ] {
            assert!(ok(json!({ "url": u })).is_err(), "{u}");
        }
        for (k, v) in [("Host", "evil.com"), ("Cookie", "a"), ("Proxy-Authorization", "a"), ("Content-Length", "1"), ("X", "a\r\nHost: evil.com"), ("X\r\nY", "a"), ("X:", "a"), ("User-Agent", "a")] {
            assert!(ok(json!({"url":"https://api.site.com/","headers":{k:v}})).is_err(), "{k}");
        }
        assert!(ok(json!({"url":"https://api.site.com/","method":"CONNECT"})).is_err());
        assert!(ok(json!({"url":"https://api.site.com/","body":"x"})).is_err());
    }

    #[test]
    fn redirects() {
        let m = man();
        let go = |first: Req, steps: Vec<(u32, &str)>| {
            let seen = RefCell::new(Vec::new());
            let n = RefCell::new(steps.into_iter());
            let r = run_with(&m, first, &|a| {
                seen.borrow_mut().push(format!("{} {} {} {}", a.method, a.url, a.headers.iter().map(|h| h.0.as_str()).collect::<Vec<_>>().join(","), a.body.len()));
                let (code, to) = n.borrow_mut().next().unwrap();
                let mut headers = vec![("set-cookie".to_string(), "s".to_string())];
                if !to.is_empty() {
                    headers.push(("location".into(), to.into()));
                }
                Ok(Answer { code, headers, body: b"ok".to_vec() })
            });
            (r, seen.into_inner())
        };
        let req = || Req { method: "POST".into(), url: "https://api.site.com/a".into(), headers: vec![("Accept".into(), "*/*".into()), ("Authorization".into(), "k".into())], body: "xy".into() };
        let (r, seen) = go(req(), vec![(302, "/b"), (307, "https://b.site.com/c"), (200, "")]);
        assert_eq!(seen, ["POST https://api.site.com/a Accept,Authorization 2", "GET https://api.site.com/b Accept,Authorization 0", "GET https://b.site.com/c Accept 0"]);
        let r = r.unwrap();
        assert_eq!((r["status"].as_u64(), r["body"].as_str(), r["url"].as_str(), r["headers"].get("set-cookie")), (Some(200), Some("ok"), Some("https://b.site.com/c"), None));
        for to in ["https://evil.com/", "//evil.com/", "http://api.site.com/", "https://127.0.0.1/"] {
            let (r, seen) = go(req(), vec![(302, to)]);
            assert!(r.is_err() && seen.len() == 1, "{to}");
        }
        for (from, to, want) in [
            ("https://a.com/x/y?z=1", "next", "https://a.com/x/next"),
            ("https://a.com/x/y?z=1", "?a=1", "https://a.com/x/y?a=1"),
            ("https://a.com/x/y", "../up?q=../1", "https://a.com/up?q=../1"),
            ("https://a.com", "next", "https://a.com/next"),
            ("https://a.com/x", "https://b.com:443/я", "https://b.com/%D1%8F"),
            ("https://a.com/x", "//b.com/y", "https://b.com/y"),
            ("https://a.com/x", "https://b.com:8443/y", "https://b.com:8443/y"),
            ("https://a.com/x", "https://b.com/?u=c:443", "https://b.com/?u=c:443"),
            ("https://a.com/x", "/r?u=https", "https://a.com/r?u=https"),
        ] {
            assert_eq!(next_url(from, "a.com", to), want, "{from} {to}");
        }
        let (r, seen) = go(req(), vec![(307, "/a"); 9]);
        assert!(r.is_err() && seen.len() == HOPS + 1);
    }
}
