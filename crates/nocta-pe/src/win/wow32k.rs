//! 32-Bit-Fassungen von kernel32-/shell32-Funktionen mit Zeiger-Strukturen (W9, D-030).
//! Siehe `user32/wow32.rs` für das Prinzip; Strukturbeschreibungen wie in [`crate::wow::convert`].

#![allow(non_snake_case)]

use crate::wow;

/// cb, lpReserved, lpDesktop, lpTitle, dwX … dwFlags, wShowWindow+cbReserved2, lpReserved2, hStd*
const STARTUPINFO_L: &[u8] = b"wpppwwwwwwwwwpppp";
/// hProcess, hThread, dwProcessId, dwThreadId
const PROCESS_INFORMATION_L: &[u8] = b"ppww";

pub(crate) fn override32(name: &str) -> Option<usize> {
    let f: usize = match name {
        "GetStartupInfoA" | "GetStartupInfoW" => GetStartupInfo32 as *const () as usize,
        "VirtualQuery" => VirtualQuery32 as *const () as usize,
        "CreateProcessA" => CreateProcessA32 as *const () as usize,
        "CreateProcessW" => CreateProcessW32 as *const () as usize,
        _ => return None,
    };
    Some(f)
}

/// shell32: Strukturen mit Zeigern. In 32 Bit packt shellapi.h seine Strukturen auf 1 Byte.
pub(crate) fn override32_shell(name: &str) -> Option<usize> {
    let f: usize = match name {
        "SHGetFileInfoW" => SHGetFileInfoW32 as *const () as usize,
        "SHFileOperationW" => SHFileOperationW32 as *const () as usize,
        "ShellExecuteExW" => ShellExecuteExW32 as *const () as usize,
        "ShellExecuteExA" => ShellExecuteExA32 as *const () as usize,
        _ => return None,
    };
    Some(f)
}

unsafe extern "win64" fn GetStartupInfo32(si: *mut u8) {
    let mut b = [0u64; 13];
    super::crtmisc::GetStartupInfoA(b.as_mut_ptr() as *mut u8);
    wow::convert(STARTUPINFO_L, b.as_ptr() as *const u8, true, si);
    *(si as *mut u32) = wow::layout_size(STARTUPINFO_L, false) as u32;
}

/// MEMORY_BASIC_INFORMATION (x86, 28 Byte): ohne PartitionId
pub(crate) unsafe extern "win64" fn VirtualQuery32(addr: usize, info: *mut u8, len: usize) -> usize {
    if info.is_null() || len < 28 {
        crate::teb::set_last_error(122); // ERROR_INSUFFICIENT_BUFFER
        return 0;
    }
    let mut b = [0u64; 6];
    if super::kernel32::VirtualQuery(addr, b.as_mut_ptr() as *mut _, 48) == 0 {
        return 0;
    }
    let w = b.as_ptr() as *const u8;
    let out = info as *mut u32;
    *out = *(w as *const u64) as u32; // BaseAddress
    *out.add(1) = *(w.add(8) as *const u64) as u32; // AllocationBase
    *out.add(2) = *(w.add(16) as *const u32); // AllocationProtect
    *out.add(3) = *(w.add(24) as *const u64) as u32; // RegionSize
    *out.add(4) = *(w.add(32) as *const u32); // State
    *out.add(5) = *(w.add(36) as *const u32); // Protect
    *out.add(6) = *(w.add(40) as *const u32); // Type
    28
}

/// STARTUPINFO hinein (32 → 64), PROCESS_INFORMATION heraus (64 → 32)
unsafe fn create32(si: *const u8, pi: *mut usize, flags: u32, f: impl FnOnce(*const u8, *mut usize) -> i32) -> i32 {
    // Platz 13: Zeiger auf die Attributliste (STARTUPINFOEX)
    let mut s = [0u64; 14];
    const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x8_0000;
    if !si.is_null() && flags & EXTENDED_STARTUPINFO_PRESENT != 0 {
        s[13] = wow::get_ptr(si.add(wow::layout_size(STARTUPINFO_L, false))) as u64;
    }
    if !si.is_null() {
        wow::convert(STARTUPINFO_L, si, false, s.as_mut_ptr() as *mut u8);
        *(s.as_mut_ptr() as *mut u32) = 104;
    }
    let mut p = [0u64; 3];
    let r = f(if si.is_null() { si } else { s.as_ptr() as *const u8 }, if pi.is_null() { pi } else { p.as_mut_ptr() as *mut usize });
    if r != 0 && !pi.is_null() {
        wow::convert(PROCESS_INFORMATION_L, p.as_ptr() as *const u8, true, pi as *mut u8);
    }
    r
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CreateProcessA32(
    app: *const u8,
    cmd: *mut u8,
    psa: usize,
    tsa: usize,
    inherit: i32,
    flags: u32,
    env: *const u8,
    cwd: *const u8,
    si: *const u8,
    pi: *mut usize,
) -> i32 {
    create32(si, pi, flags, |si, pi| super::process::CreateProcessA(app, cmd, psa, tsa, inherit, flags, env, cwd, si, pi))
}
#[allow(clippy::too_many_arguments)]
unsafe extern "win64" fn CreateProcessW32(
    app: *const u16,
    cmd: *mut u16,
    psa: usize,
    tsa: usize,
    inherit: i32,
    flags: u32,
    env: *const u8,
    cwd: *const u16,
    si: *const u8,
    pi: *mut usize,
) -> i32 {
    create32(si, pi, flags, |si, pi| super::process::CreateProcessW(app, cmd, psa, tsa, inherit, flags, env, cwd, si, pi))
}

// ---- shell32 ------------------------------------------------------------------------------------

/// SHFILEINFOW (32 Bit): hIcon@0, iIcon@4, dwAttributes@8, Namen ab 12 (680 Byte)
unsafe extern "win64" fn SHGetFileInfoW32(path: *const u16, attrs: u32, info: *mut u8, size: u32, flags: u32) -> usize {
    if info.is_null() || size < 692 {
        return super::shell32::SHGetFileInfoW(path, attrs, std::ptr::null_mut(), 0, flags);
    }
    let mut b = vec![0u64; 87];
    let r = super::shell32::SHGetFileInfoW(path, attrs, b.as_mut_ptr() as *mut u8, 696, flags);
    let w = b.as_ptr() as *const u8;
    *(info as *mut u32) = *(w as *const u64) as u32;
    std::ptr::copy_nonoverlapping(w.add(8), info.add(4), 8);
    std::ptr::copy_nonoverlapping(w.add(16), info.add(12), 680);
    r
}

/// SHFILEOPSTRUCTW (32 Bit, gepackt): hwnd@0, wFunc@4, pFrom@8, pTo@12, fFlags@16 (WORD),
/// fAnyOperationsAborted@18, hNameMappings@22, lpszProgressTitle@26
unsafe extern "win64" fn SHFileOperationW32(op: *mut u8) -> i32 {
    if op.is_null() {
        return super::shell32::SHFileOperationW(op);
    }
    let rd = |o: usize| (op.add(o) as *const u32).read_unaligned() as i32 as i64 as u64;
    let mut b = [0u64; 7];
    b[0] = rd(0);
    b[1] = rd(4) & 0xFFFF_FFFF;
    b[2] = rd(8);
    b[3] = rd(12);
    b[4] = (op.add(16) as *const u16).read_unaligned() as u64;
    b[5] = rd(22);
    b[6] = rd(26);
    let r = super::shell32::SHFileOperationW(b.as_mut_ptr() as *mut u8);
    let aborted = *((b.as_ptr() as *const u8).add(36) as *const u32);
    (op.add(18) as *mut u32).write_unaligned(aborted);
    r
}

/// SHELLEXECUTEINFOW: alle Felder 4 Byte breit, also ohne Packungsfragen (60 Byte)
const SHELLEXECUTEINFO_L: &[u8] = b"wwpppppwppppwpp";
unsafe extern "win64" fn ShellExecuteExW32(info: *mut u8) -> i32 {
    shell_execute_ex32(info, true)
}
unsafe extern "win64" fn ShellExecuteExA32(info: *mut u8) -> i32 {
    shell_execute_ex32(info, false)
}
unsafe fn shell_execute_ex32(info: *mut u8, wide: bool) -> i32 {
    if info.is_null() || *(info as *const u32) < 60 {
        crate::teb::set_last_error(87);
        return 0;
    }
    let mut b = [0u64; 14];
    wow::convert(SHELLEXECUTEINFO_L, info, false, b.as_mut_ptr() as *mut u8);
    *(b.as_mut_ptr() as *mut u32) = 112;
    let b64 = b.as_mut_ptr() as *mut u8;
    let r = if wide { super::shell32::ShellExecuteExW(b64) } else { super::shell32::ShellExecuteExA(b64) };
    wow::convert(SHELLEXECUTEINFO_L, b.as_ptr() as *const u8, true, info);
    *(info as *mut u32) = 60;
    r
}
