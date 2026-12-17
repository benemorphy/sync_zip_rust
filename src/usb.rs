//! Drive / USB detection and hints.

use crate::model::DriveInfo;
use std::path::Path;

#[cfg(windows)]
mod w {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetDriveTypeW(root: *const u16) -> u32;
        pub fn GetDiskFreeSpaceExW(dir: *const u16, free: *mut u64, total: *mut u64, avail: *mut u64) -> i32;
        pub fn GetVolumeInformationW(root: *const u16, name: *mut u16, n: u32, serial: *mut u32,
            maxc: *mut u32, flags: *mut u32, fs: *mut u16, fsn: u32) -> i32;
    }
}

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

pub fn list_drives() -> Vec<DriveInfo> {
    let mut out = Vec::new();
    #[cfg(windows)]
    for c in b'C'..=b'Z' {
        let letter = (c as char).to_string();
        let root = format!("{}:\\", letter);
        let w = wide(&root);
        unsafe {
            let dt = w::GetDriveTypeW(w.as_ptr());
            if dt == 0 || dt == 1 { continue; }
            let mut free = 0u64; let mut total = 0u64; let mut avail = 0u64;
            let _ = w::GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, &mut avail);
            if total == 0 { continue; }
            let mut label = vec![0u16; 256];
            let mut serial = 0u32;
            let ok = w::GetVolumeInformationW(w.as_ptr(), label.as_mut_ptr(), 256, &mut serial, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), 0);
            let label = if ok != 0 { String::from_utf16_lossy(&label[..label.iter().position(|&x| x == 0).unwrap_or(0)]) } else { String::new() };
            let (dtype, removable) = match dt {
                2 => ("removable", true), 3 => ("fixed", false), 4 => ("remote", false),
                5 => ("cdrom", false), 6 => ("ramdisk", false), _ => ("unknown", false),
            };
            out.push(DriveInfo { letter: letter.clone(), root, drive_type: dtype.into(), removable, label, free_bytes: free, total_bytes: total });
        }
    }
    out
}

pub fn is_removable_path(p: &Path) -> bool {
    let s = p.to_string_lossy();
    let letter = s.chars().next().map(|c| c.to_ascii_uppercase()).unwrap_or('C');
    let root = format!("{}:\\", letter);
    let w = wide(&root);
    #[cfg(windows)]
    unsafe { w::GetDriveTypeW(w.as_ptr()) == 2 }
    #[cfg(not(windows))]
    true
}

pub fn drive_hint(zip_path: &Path) -> String {
    let s = zip_path.to_string_lossy();
    let letter = s.chars().next().map(|c| c.to_ascii_uppercase()).unwrap_or('?').to_string();
    if is_removable_path(zip_path) {
        format!("{}: 可移动磁盘 — 已启用 U 盘优化（存储不压缩/对齐）", letter)
    } else {
        format!("{}: 固定磁盘", letter)
    }
}
