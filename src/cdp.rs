// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

pub fn http_json(port: u16, path: &str) -> Option<Value> {
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(500)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").ok()?;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 8192];
    let mut need: Option<usize> = None;
    loop {
        match s.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(_) => break,
        }
        if need.is_none() {
            if let Some(p) = find(&buf, b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..p]).to_ascii_lowercase();
                let len = head.lines().find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)));
                need = Some(p + 4 + len.unwrap_or(usize::MAX / 2));
            }
        }
        if let Some(n) = need {
            if buf.len() >= n {
                break;
            }
        }
    }
    let p = find(&buf, b"\r\n\r\n")?;
    serde_json::from_slice(&buf[p + 4..]).ok()
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

pub struct Cdp {
    ws: WebSocket<TcpStream>,
    next: u64,
    pub events: Vec<Value>,
}

impl Cdp {
    pub fn attach(port: u16) -> Result<Cdp, String> {
        let list = http_json(port, "/json/list").ok_or("нет ответа DevTools")?;
        let page = list
            .as_array()
            .and_then(|a| a.iter().find(|t| t["type"] == "page"))
            .ok_or("нет страницы")?;
        let url = page["webSocketDebuggerUrl"].as_str().ok_or("нет адреса страницы")?.to_string();
        let stream = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2)).map_err(|e| e.to_string())?;
        stream.set_read_timeout(Some(Duration::from_millis(200))).map_err(|e| e.to_string())?;
        let (ws, _) = tungstenite::client(url.as_str(), stream).map_err(|e| format!("ws: {e}"))?;
        Ok(Cdp { ws, next: 0, events: Vec::new() })
    }

    pub fn attach_browser(port: u16) -> Result<Cdp, String> {
        let v = http_json(port, "/json/version").ok_or("нет ответа DevTools")?;
        let url = v["webSocketDebuggerUrl"].as_str().ok_or("нет адреса браузера")?.to_string();
        let stream = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(2)).map_err(|e| e.to_string())?;
        stream.set_read_timeout(Some(Duration::from_millis(200))).map_err(|e| e.to_string())?;
        let (ws, _) = tungstenite::client(url.as_str(), stream).map_err(|e| format!("ws: {e}"))?;
        Ok(Cdp { ws, next: 0, events: Vec::new() })
    }

    pub fn call(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        let msg = json!({ "id": id, "method": method, "params": params }).to_string();
        self.ws.send(Message::Text(msg)).map_err(|e| format!("send: {e}"))?;
        let deadline = Instant::now() + timeout;
        loop {
            if Instant::now() > deadline {
                return Err(format!("{method}: нет ответа"));
            }
            match self.ws.read() {
                Ok(Message::Text(t)) => {
                    let v: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                    if v["id"].as_u64() == Some(id) {
                        if let Some(e) = v.get("error") {
                            return Err(format!("{method}: {e}"));
                        }
                        return Ok(v["result"].clone());
                    }
                    if v.get("method").is_some() && self.events.len() < 200 {
                        self.events.push(v);
                    }
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(e) => return Err(format!("read: {e}")),
            }
        }
    }

    pub fn eval(&mut self, expr: &str, timeout: Duration) -> Result<Value, String> {
        let r = self.call(
            "Runtime.evaluate",
            json!({ "expression": expr, "awaitPromise": true, "returnByValue": true }),
            timeout,
        )?;
        if let Some(ex) = r.get("exceptionDetails") {
            return Err(format!("js: {}", ex["text"]));
        }
        Ok(r["result"]["value"].clone())
    }

    pub fn next_event(&mut self, wait: Duration) -> Result<Option<Value>, String> {
        if !self.events.is_empty() {
            return Ok(Some(self.events.remove(0)));
        }
        let deadline = Instant::now() + wait;
        while Instant::now() < deadline {
            match self.ws.read() {
                Ok(Message::Text(t)) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&t) {
                        if v.get("method").is_some() {
                            return Ok(Some(v));
                        }
                    }
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(e) => return Err(format!("read: {e}")),
            }
        }
        Ok(None)
    }

    pub fn wait_event(&mut self, method: &str, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(i) = self.events.iter().position(|e| e["method"] == method) {
                self.events.remove(i);
                return true;
            }
            if Instant::now() > deadline {
                return false;
            }
            match self.ws.read() {
                Ok(Message::Text(t)) => {
                    if let Ok(v) = serde_json::from_str::<Value>(&t) {
                        if v.get("method").is_some() && self.events.len() < 200 {
                            self.events.push(v);
                        }
                    }
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => return false,
            }
        }
    }
}
