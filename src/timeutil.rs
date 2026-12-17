//! Local-time <-> unix <-> DOS datetime helpers.
//! ZIP DOS timestamps are local time with 2-second resolution.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[cfg(windows)]
mod win {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct SystemTime {
        pub y: u16, pub m: u16, pub dow: u16, pub d: u16,
        pub h: u16, pub mi: u16, pub s: u16, pub ms: u16,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct FileTime { pub lo: u32, pub hi: u32 }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn FileTimeToLocalFileTime(a: *const FileTime, b: *mut FileTime) -> i32;
        pub fn FileTimeToSystemTime(a: *const FileTime, b: *mut SystemTime) -> i32;
        pub fn LocalFileTimeToFileTime(a: *const FileTime, b: *mut FileTime) -> i32;
        pub fn SystemTimeToFileTime(a: *const SystemTime, b: *mut FileTime) -> i32;
        pub fn GetDriveTypeW(root: *const u16) -> u32;
    }
    pub const EPOCH_DIFF_SECS: i64 = 11_644_473_600;
    impl FileTime {
        pub fn from_unix(secs: i64) -> Self {
            let t = secs.saturating_add(EPOCH_DIFF_SECS) as u128 * 10_000_000;
            FileTime { lo: (t & 0xFFFF_FFFF) as u32, hi: (t >> 32) as u32 }
        }
        pub fn to_unix(self) -> i64 {
            let t = ((self.hi as u128) << 32 | self.lo as u128) / 10_000_000;
            t as i64 - EPOCH_DIFF_SECS
        }
    }
}

/// Convert a unix timestamp to local calendar components (y,m,d,h,mi,s).
pub fn unix_to_local(secs: i64) -> (i32, u32, u32, u32, u32, u32) {
    #[cfg(windows)]
    {
        unsafe {
            let ft = win::FileTime::from_unix(secs);
            let mut lft = win::FileTime::default();
            if win::FileTimeToLocalFileTime(&ft, &mut lft) != 0 {
                let mut st = win::SystemTime::default();
                if win::FileTimeToSystemTime(&lft, &mut st) != 0 {
                    return (st.y as i32, st.m as u32, st.d as u32, st.h as u32, st.mi as u32, st.s as u32);
                }
            }
        }
    }
    civil_from_days(secs)
}

/// Convert local calendar components back to a unix timestamp.
pub fn local_to_unix(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> i64 {
    #[cfg(windows)]
    {
        unsafe {
            let st = win::SystemTime { y: y as u16, m: mo as u16, dow: 0, d: d as u16,
                h: h as u16, mi: mi as u16, s: s as u16, ms: 0 };
            let mut lft = win::FileTime::default();
            if win::SystemTimeToFileTime(&st, &mut lft) != 0 {
                let mut ft = win::FileTime::default();
                if win::LocalFileTimeToFileTime(&lft, &mut ft) != 0 {
                    return ft.to_unix();
                }
            }
        }
    }
    days_from_civil(y, mo, d) * 86400 + h as i64 * 3600 + mi as i64 * 60 + s as i64
}

fn civil_from_days(secs: i64) -> (i32, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let z = days + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32, (rem / 3600) as u32, ((rem % 3600) / 60) as u32, (rem % 60) as u32)
}

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = (y - era * 400) as i64;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Unix -> DOS (date, time) local-time pair.
pub fn unix_to_dos_opt(unix: i64) -> Option<(u16, u16)> {
    let (y, mo, d, h, mi, s) = unix_to_local(unix);
    if !(1980..=2107).contains(&y) { return None; }
    let date = ((d as u16) & 0x1f) | (((mo as u16) & 0xf) << 5) | (((y - 1980) as u16) << 9);
    let time = (((s as u16) / 2) & 0x1f) | (((mi as u16) & 0x3f) << 5) | (((h as u16) & 0x1f) << 11);
    Some((date, time))
}

/// DOS (date, time) -> unix seconds (local time interpreted via local_to_unix).
pub fn dos_to_unix(date: u16, time: u16) -> i64 {
    let y = 1980 + ((date >> 9) & 0x7f) as i32;
    let mo = ((date >> 5) & 0x0f) as u32;
    let d = (date & 0x1f) as u32;
    let h = ((time >> 11) & 0x1f) as u32;
    let mi = ((time >> 5) & 0x3f) as u32;
    let s = ((time & 0x1f) * 2) as u32;
    local_to_unix(y, mo.max(1), d.max(1), h, mi, s)
}


#[cfg(windows)]
mod filetime_api {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct FILETIME { pub lo: u32, pub hi: u32 }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn CreateFileW(name: *const u16, access: u32, share: u32, sec: *mut core::ffi::c_void,
            disp: u32, flags: u32, tmpl: usize) -> isize;
        pub fn SetFileTime(h: isize, c: *const FILETIME, a: *const FILETIME, w: *const FILETIME) -> i32;
        pub fn CloseHandle(h: isize) -> i32;
    }
}

/// Set the file's modification time (unix seconds) via Win32 SetFileTime.
pub fn set_mtime(path: &std::path::Path, unix_secs: i64) -> bool {
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let h = filetime_api::CreateFileW(wide.as_ptr(), 0x100, 0x7, std::ptr::null_mut(), 3, 0x0200_0000, 0);
        if h == -1isize { return false; }
        let ft = filetime_api::FILETIME { lo: filetime_api::FILETIME { ..Default::default() }.lo, hi: 0 };
        let _ = ft;
        let t = (unix_secs.saturating_add(11_644_473_600_i64) as u128) * 10_000_000u128;
        let f = filetime_api::FILETIME { lo: (t & 0xFFFF_FFFF) as u32, hi: (t >> 32) as u32 };
        let ok = filetime_api::SetFileTime(h, std::ptr::null(), std::ptr::null(), &f) != 0;
        filetime_api::CloseHandle(h);
        ok
    }
    #[cfg(not(windows))]
    { let _ = (path, unix_secs); false }
}
