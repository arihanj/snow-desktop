//! "Start with Windows": one value under the user's own Run key, so it needs no admin rights.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use windows::Win32::System::Registry::*;
use windows::core::{PCWSTR, w};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Where Task Manager and Settings note that the user switched an entry off.
const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
const NAME: PCWSTR = w!("SnowDesktop");

/// This copy of the program, in quotes, with a closing zero.
fn command() -> Option<Vec<u16>> {
    let exe = std::env::current_exe().ok()?;
    let quote = || [u16::from(b'"')].into_iter();
    Some(quote().chain(exe.as_os_str().encode_wide()).chain(quote()).chain([0]).collect())
}

fn read(key: PCWSTR, kind: REG_ROUTINE_FLAGS, to: *mut c_void, mut bytes: u32) -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, NAME, kind, None, Some(to), Some(&mut bytes)) }.is_ok()
}

pub fn is_on() -> bool {
    let Some(ours) = command() else { return false };
    let mut found = vec![0u16; ours.len()];
    let mut approved = [0u8; 12];
    let there = read(RUN, RRF_RT_REG_SZ, found.as_mut_ptr().cast(), size_of_val(&found[..]) as u32);
    let switched_off = read(APPROVED, RRF_RT_REG_BINARY, approved.as_mut_ptr().cast(), 12) && approved[0] & 1 == 1;
    // Windows does not mind upper or lower case in a path, and reports it the way it was typed.
    let lower = |s: &[u16]| String::from_utf16_lossy(s).to_lowercase();
    there && lower(&found) == lower(&ours) && !switched_off
}

pub fn set(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME);
        } else if let Some(c) = command() {
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(c.as_ptr().cast()), size_of_val(&c[..]) as u32);
        }
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, NAME);
    }
}
