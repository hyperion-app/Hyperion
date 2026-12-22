// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

const MAGIC: &[u8; 8] = b"HYPSET01";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Info {
    pub version: String,
    pub sha256: String,
    pub size: u64,
}

struct Found<'a> {
    stub_len: usize,
    info: Info,
    packed: &'a [u8],
}

fn find(data: &[u8]) -> Option<Found<'_>> {
    let n = data.len();
    if n < 20 || &data[n - 8..] != MAGIC {
        return None;
    }
    let plen = u64::from_le_bytes(data[n - 16..n - 8].try_into().ok()?) as usize;
    let jlen = u32::from_le_bytes(data[n - 20..n - 16].try_into().ok()?) as usize;
    let jend = n - 20;
    let jstart = jend.checked_sub(jlen)?;
    let pstart = jstart.checked_sub(plen)?;
    let info: Info = serde_json::from_slice(&data[jstart..jend]).ok()?;
    Some(Found { stub_len: pstart, info, packed: &data[pstart..jstart] })
}

pub fn info(data: &[u8]) -> Option<Info> {
    find(data).map(|f| f.info)
}

pub fn stub(data: &[u8]) -> &[u8] {
    match find(data) {
        Some(f) => &data[..f.stub_len],
        None => data,
    }
}

pub fn unpack(data: &[u8]) -> Result<(Info, Vec<u8>), String> {
    let f = find(data).ok_or("в установщике нет программы")?;
    let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(f.packed, f.info.size as usize + 1).map_err(|e| format!("распаковка: {e:?}"))?;
    if raw.len() as u64 != f.info.size || crate::sha256_hex(&raw) != f.info.sha256 {
        return Err("программа внутри установщика повреждена".into());
    }
    Ok((f.info, raw))
}

pub fn append(setup: &[u8], program: &[u8], version: &str) -> Vec<u8> {
    let base = stub(setup);
    let packed = miniz_oxide::deflate::compress_to_vec(program, 9);
    let info = Info { version: version.to_string(), sha256: crate::sha256_hex(program), size: program.len() as u64 };
    let json = serde_json::to_vec(&info).expect("json");
    let mut out = Vec::with_capacity(base.len() + packed.len() + json.len() + 20);
    out.extend_from_slice(base);
    out.extend_from_slice(&packed);
    out.extend_from_slice(&json);
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&(packed.len() as u64).to_le_bytes());
    out.extend_from_slice(MAGIC);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let stub_bytes = b"MZ stub of setup".to_vec();
        let prog: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let s = append(&stub_bytes, &prog, "0.2.0");
        assert_eq!(stub(&s), &stub_bytes[..]);
        let (i, raw) = unpack(&s).unwrap();
        assert_eq!(i.version, "0.2.0");
        assert_eq!(raw, prog);
        let s2 = append(&s, b"new", "0.3.0");
        assert_eq!(stub(&s2), &stub_bytes[..]);
        assert_eq!(unpack(&s2).unwrap().1, b"new");
        let mut bad = s.clone();
        bad[stub_bytes.len() + 10] ^= 0xff;
        assert!(unpack(&bad).is_err());
        assert!(unpack(&stub_bytes).is_err());
        assert!(info(&stub_bytes).is_none());
    }
}
