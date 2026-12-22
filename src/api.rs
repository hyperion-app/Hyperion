// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use crate::engine::EngReq;
use crate::http;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub struct Api {
    eng: mpsc::Sender<EngReq>,
    token: Option<(String, Instant)>,
    hashes: HashMap<String, String>,
    version: String,
}

impl Api {
    pub fn new(eng: mpsc::Sender<EngReq>) -> Api {
        Api { eng, token: None, hashes: HashMap::new(), version: String::new() }
    }

    pub fn eval(&self, js: String) -> Result<Value, String> {
        let (tx, rx) = mpsc::channel();
        let wait = Duration::from_secs(25);
        self.eng.send(EngReq::Eval(js, tx, Instant::now() + wait - Duration::from_secs(1))).map_err(|_| "движок остановлен".to_string())?;
        rx.recv_timeout(wait).map_err(|_| "движок не ответил".to_string())?
    }

    fn token(&mut self, fresh: bool) -> Result<String, String> {
        if !fresh {
            if let Some((t, at)) = &self.token {
                if at.elapsed() < Duration::from_secs(30 * 60) {
                    return Ok(t.clone());
                }
            }
        }
        let t = self.eval("__h.rawToken()".into())?.as_str().unwrap_or("").to_string();
        if t.len() < 50 {
            return Err("ядро не дало токен".into());
        }
        self.token = Some((t.clone(), Instant::now()));
        Ok(t)
    }

    fn hash(&mut self, op: &str, fresh: bool) -> Result<String, String> {
        if fresh || self.hashes.is_empty() {
            let v = self.eval("__h.hashes()".into())?;
            let map: HashMap<String, String> = serde_json::from_str(v.as_str().unwrap_or("{}")).map_err(|e| format!("хеши: {e}"))?;
            crate::log(&format!("хешей GraphQL: {}", map.len()));
            self.hashes = map;
        }
        self.hashes.get(op).cloned().ok_or_else(|| format!("нет хеша для {op}"))
    }

    fn version(&mut self) -> String {
        if self.version.is_empty() {
            self.version = crate::cli::run(&["version"]).ok().and_then(|v| v["cli"].as_str().map(str::to_string)).unwrap_or_else(|| "1.3.14.3042".into());
        }
        self.version.clone()
    }

    pub fn query(&mut self, op: &str, vars: Value) -> Result<Value, String> {
        let ver = self.version();
        let mut fresh_token = false;
        let mut fresh_hash = false;
        for _ in 0..3 {
            let tok = self.token(fresh_token)?;
            let hash = self.hash(op, fresh_hash)?;
            let body = json!({
                "variables": vars,
                "operationName": op,
                "extensions": { "persistedQuery": { "version": 1, "sha256Hash": hash } }
            })
            .to_string();
            let headers = format!(
                "Authorization: Bearer {tok}\r\nContent-Type: application/json;charset=UTF-8\r\nAccept: application/json\r\nAccept-Language: ru\r\nApp-Platform: Win32_x86_64\r\nSpotify-App-Version: {ver}"
            );
            let agent = format!("Spotify/{ver} Win32_x86_64/0 (PC desktop)");
            let r = http::request_as(&agent, "POST", "api-partner.spotify.com", "/pathfinder/v2/query", &headers, Some(body.as_bytes()))?;
            let text = String::from_utf8_lossy(&r.body);
            if r.code == 401 && !fresh_token {
                fresh_token = true;
                continue;
            }
            if (r.code == 412 || text.contains("PersistedQueryNotFound")) && !fresh_hash {
                fresh_hash = true;
                continue;
            }
            if r.code != 200 {
                return Err(format!("{op}: {} {}", r.code, http::head(&text, 200)));
            }
            let v: Value = serde_json::from_slice(&r.body).map_err(|e| format!("{op}: {e}"))?;
            if v["data"].is_null() {
                return Err(format!("{op}: {}", http::head(&text, 300)));
            }
            return Ok(v["data"].clone());
        }
        Err(format!("{op}: не удалось"))
    }

    pub fn spclient(&mut self, path: &str) -> Result<Value, String> {
        let ver = self.version();
        let tok = self.token(false)?;
        let headers = format!("Authorization: Bearer {tok}\r\nAccept: application/json\r\nAccept-Language: ru\r\nApp-Platform: Win32_x86_64\r\nSpotify-App-Version: {ver}");
        let agent = format!("Spotify/{ver} Win32_x86_64/0 (PC desktop)");
        let r = http::request_as(&agent, "GET", "spclient.wg.spotify.com", path, &headers, None)?;
        if r.code != 200 {
            return Err(format!("spclient {path}: {} {}", r.code, http::head(&String::from_utf8_lossy(&r.body), 200)));
        }
        serde_json::from_slice(&r.body).map_err(|e| format!("spclient {path}: {e}"))
    }

    pub fn spclient_post(&mut self, path: &str, body: &Value) -> Result<Value, String> {
        let ver = self.version();
        let tok = self.token(false)?;
        let headers = format!("Authorization: Bearer {tok}\r\nContent-Type: application/json\r\nAccept: application/json\r\nAccept-Language: ru\r\nApp-Platform: Win32_x86_64\r\nSpotify-App-Version: {ver}");
        let agent = format!("Spotify/{ver} Win32_x86_64/0 (PC desktop)");
        let body = body.to_string();
        let r = http::request_as(&agent, "POST", "spclient.wg.spotify.com", path, &headers, Some(body.as_bytes()))?;
        if r.code != 200 {
            return Err(format!("spclient {path}: {} {}", r.code, http::head(&String::from_utf8_lossy(&r.body), 200)));
        }
        serde_json::from_slice(&r.body).map_err(|e| format!("spclient {path}: {e}"))
    }

    pub fn play_pages(&mut self, ctx: &str, uris: &[String], index: usize, feature: &str) -> Result<(), String> {
        let js = format!(
            "__h.playPages({}, {}, {index}, {})",
            serde_json::to_string(ctx).unwrap_or_default(),
            serde_json::to_string(uris).unwrap_or_default(),
            serde_json::to_string(feature).unwrap_or_default()
        );
        let r = self.eval(js)?;
        let s = r.as_str().unwrap_or("");
        if s.contains("\"error\":0") || s.is_empty() {
            Ok(())
        } else {
            Err(format!("play: {s}"))
        }
    }

    pub fn play(&mut self, ctx: &str, track: Option<&str>) -> Result<(), String> {
        self.play_opt(ctx, track, false)
    }

    pub fn play_opt(&mut self, ctx: &str, track: Option<&str>, shuffle: bool) -> Result<(), String> {
        let js = format!(
            "__h.play({}, {}, 'hyperion', {shuffle})",
            serde_json::to_string(ctx).unwrap_or_default(),
            track.map(|t| serde_json::to_string(t).unwrap_or_default()).unwrap_or_else(|| "null".into())
        );
        let r = self.eval(js)?;
        let s = r.as_str().unwrap_or("");
        if s.contains("\"error\":0") || s.is_empty() {
            Ok(())
        } else {
            Err(format!("play: {s}"))
        }
    }
}
