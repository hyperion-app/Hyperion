// Hyperion, https://github.com/hyperion-app/Hyperion
// Copyright (C) 2026 TerraMiner
// SPDX-License-Identifier: GPL-3.0-only

use std::cell::Cell;
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
use windows::Win32::System::RemoteDesktop::*;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static TICK: Cell<u32> = const { Cell::new(0) };
    static LOCKED: Cell<bool> = const { Cell::new(false) };
}

pub fn poll(seen: bool, playing: bool) {
    let want = seen && playing;
    if want {
        let n = TICK.get();
        TICK.set(n.wrapping_add(1));
        if !ON.get() || n % 4 == 0 {
            LOCKED.set(locked() == Some(true));
        }
    }
    let want = want && !LOCKED.get();
    if ON.replace(want) == want {
        return;
    }
    let flags = if want { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
    let ok = unsafe { SetThreadExecutionState(flags) }.0 != 0;
    crate::log(match (want, ok) {
        (true, true) => "экран не гаснет: окно на виду, музыка играет",
        (false, true) => "экран гаснет как настроено в Windows",
        (_, false) => "экран: Windows не приняла просьбу",
    });
}

fn locked() -> Option<bool> {
    unsafe {
        let mut p = windows::core::PWSTR::null();
        let mut n = 0u32;
        WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut p, &mut n).ok()?;
        if p.is_null() {
            return None;
        }
        let i = p.0 as *const WTSINFOEXW;
        let r = (n as usize >= std::mem::size_of::<WTSINFOEXW>() && (*i).Level == 1).then(|| (*i).Data.WTSInfoExLevel1.SessionFlags as u32 == WTS_SESSIONSTATE_LOCK);
        WTSFreeMemory(p.0 as _);
        r
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn windows_tells_if_locked() {
        assert!(super::locked().is_some());
    }
}
