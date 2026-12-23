// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use serde_json::Value;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn spotify_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Spotify")
}

pub fn run(args: &[&str]) -> Result<Value, String> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = Command::new(spotify_dir().join("spotify_cli.exe"))
        .args(args)
        .args(["--format", "json"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spotify_cli: {e}"))?;
    let (mut so, mut se) = (child.stdout.take(), child.stderr.take());
    let t_out = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(s) = so.as_mut() {
            let _ = s.read_to_end(&mut b);
        }
        b
    });
    let t_err = std::thread::spawn(move || {
        let mut b = Vec::new();
        if let Some(s) = se.as_mut() {
            let _ = s.read_to_end(&mut b);
        }
        b
    });
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("spotify_cli {}: нет ответа 20 с", args.join(" ")));
            }
        }
    };
    let out = std::process::Output { status, stdout: t_out.join().unwrap_or_default(), stderr: t_err.join().unwrap_or_default() };
    let text = String::from_utf8_lossy(&out.stdout);
    let text = text.trim();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("spotify_cli {}: {}{}", args.join(" "), text, err.trim()));
    }
    if text.is_empty() {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_string())))
}

pub fn playlist_all(uri: &str) -> Result<Value, String> {
    const PAGE: usize = 2000;
    let page = PAGE.to_string();
    let mut p = run(&["playlist", "get", uri, "--limit", &page])?;
    let total = p["track_count"].as_u64().unwrap_or(u64::MAX) as usize;
    let mut rows = p["tracks"].as_array().cloned().unwrap_or_default();
    let mut more = false;
    while !rows.is_empty() && rows.len() % PAGE == 0 && rows.len() < total {
        let at = rows.len().to_string();
        match run(&["playlist", "get", uri, "--limit", &page, "--offset", &at]) {
            Ok(n) => {
                let next = n["tracks"].as_array().cloned().unwrap_or_default();
                if next.is_empty() || next[..] == rows[rows.len() - next.len().min(rows.len())..] {
                    more = !next.is_empty();
                    break;
                }
                rows.extend(next);
            }
            Err(e) => {
                crate::log(&format!("плейлист {uri}: строки с {at} не получены: {e}"));
                more = true;
                break;
            }
        }
    }
    if p.is_object() {
        p["tracks"] = Value::Array(rows);
        p["more"] = Value::Bool(more);
    }
    Ok(p)
}

pub fn logged_in() -> bool {
    run(&["status"]).map(|v| v["logged_in"] == true).unwrap_or(false)
}
