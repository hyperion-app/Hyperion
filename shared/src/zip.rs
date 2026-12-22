// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

#[derive(Debug, PartialEq, Clone)]
pub enum ZipErr {
    Broken(&'static str),
    TooBig,
    Extra(String),
}

fn u16_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(i..i.checked_add(2)?)?.try_into().ok()?) as usize)
}

fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?) as usize)
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & (0u32.wrapping_sub(c & 1)));
        }
    }
    !c
}

pub fn read(data: &[u8], limit: &dyn Fn(&str) -> Option<usize>, max_files: usize) -> Result<Vec<(String, Vec<u8>)>, ZipErr> {
    use ZipErr::*;
    let bad = Broken("оборван");
    let end = data.len().checked_sub(22).ok_or(Broken("короткий"))?;
    if !data[end..].starts_with(b"PK\x05\x06") || u16_at(data, end + 20) != Some(0) {
        return Err(Broken("нет оглавления"));
    }
    let g = |i| u16_at(data, end + i).ok_or(bad.clone());
    let (disk, cd_disk, here, count) = (g(4)?, g(6)?, g(8)?, g(10)?);
    let cd_len = u32_at(data, end + 12).ok_or(bad.clone())?;
    let cd_at = u32_at(data, end + 16).ok_or(bad.clone())?;
    if disk != 0 || cd_disk != 0 || here != count || cd_at.checked_add(cd_len) != Some(end) {
        return Err(Broken("оглавление"));
    }
    if count == 0 || count > max_files {
        return Err(Broken("число файлов"));
    }
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut taken: Vec<(usize, usize)> = Vec::new();
    let mut p = cd_at;
    for _ in 0..count {
        if data.get(p..p + 4) != Some(b"PK\x01\x02") {
            return Err(Broken("запись оглавления"));
        }
        let w = |i| u16_at(data, p + i).ok_or(bad.clone());
        let d = |i| u32_at(data, p + i).ok_or(bad.clone());
        let (flags, method, crc, packed, size) = (w(8)?, w(10)?, d(16)?, d(20)?, d(24)?);
        let (nlen, xlen, clen, at) = (w(28)?, w(30)?, w(32)?, d(42)?);
        let raw = data.get(p + 46..p + 46 + nlen).ok_or(bad.clone())?;
        p = p + 46 + nlen + xlen + clen;
        if p > end {
            return Err(bad);
        }
        let name = std::str::from_utf8(raw).map_err(|_| Broken("имя файла"))?;
        let Some(max) = limit(name) else {
            return Err(Extra(name.chars().filter(|c| !c.is_control()).take(60).collect()));
        };
        if out.iter().any(|(n, _)| n == name) {
            return Err(Broken("файл дважды"));
        }
        if flags & 1 != 0 || (method != 0 && method != 8) {
            return Err(Broken("шифрование или неизвестное сжатие"));
        }
        if size > max || packed > max + 1024 {
            return Err(TooBig);
        }
        if data.get(at..at.saturating_add(4)) != Some(b"PK\x03\x04") {
            return Err(Broken("заголовок файла"));
        }
        let (n2, x2) = (u16_at(data, at + 26).ok_or(bad.clone())?, u16_at(data, at + 28).ok_or(bad.clone())?);
        if data.get(at + 30..at + 30 + n2) != Some(raw) || u16_at(data, at + 8) != Some(method) {
            return Err(Broken("заголовок не совпал с оглавлением"));
        }
        let from = at + 30 + n2 + x2;
        let to = from + packed;
        if to > cd_at || taken.iter().any(|&(a, b)| at < b && a < to) {
            return Err(Broken("файлы внахлёст"));
        }
        taken.push((at, to));
        let body = data.get(from..to).ok_or(bad.clone())?;
        let body = if method == 0 {
            body.to_vec()
        } else {
            miniz_oxide::inflate::decompress_to_vec_with_limit(body, size).map_err(|_| Broken("распаковка"))?
        };
        if body.len() != size || crc32(&body) as usize != crc {
            return Err(Broken("контрольная сумма"));
        }
        out.push((name.to_string(), body));
    }
    if p != end {
        return Err(Broken("оглавление"));
    }
    Ok(out)
}

pub fn write(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut cd) = (Vec::new(), Vec::new());
    for (name, body) in files {
        let at = out.len() as u32;
        let packed = miniz_oxide::deflate::compress_to_vec(body, 9);
        let (method, bytes): (u16, &[u8]) = if packed.len() < body.len() { (8, &packed) } else { (0, body) };
        let mut h = Vec::new();
        for v in [20u16, 0x800, method, 0, 0x21] {
            h.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc32(body), bytes.len() as u32, body.len() as u32] {
            h.extend_from_slice(&v.to_le_bytes());
        }
        h.extend_from_slice(&(name.len() as u16).to_le_bytes());
        h.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&h);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(bytes);
        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&h);
        cd.extend_from_slice(&[0; 10]);
        cd.extend_from_slice(&at.to_le_bytes());
        cd.extend_from_slice(name.as_bytes());
    }
    let at = out.len() as u32;
    let n = files.len() as u16;
    out.extend_from_slice(&cd);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&(cd.len() as u32).to_le_bytes());
    out.extend_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}
