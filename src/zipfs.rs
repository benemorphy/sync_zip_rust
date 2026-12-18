//! Zip virtual FS: read entries from a zip central directory (no extraction).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::path::Path;
use crate::timeutil;
use zip::ZipArchive;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ZipEntry {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub compressed_size: u64,
    pub crc32: u32,
    pub mtime: i64,
    pub index: usize,
    pub method: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ZipIndex {
    pub zip_path: String,
    pub zip_size: u64,
    pub zip_mtime: i64,
    pub entries: BTreeMap<String, ZipEntry>,
    pub dirs: Vec<String>,
    pub has_mtime: bool,
}

fn norm(name: &str) -> String {
    let n = name.replace('\\', "/");
    let n = n.trim_start_matches('/');
    n.trim_end_matches('/').to_string()
}

pub fn read_zip_index(zip_path: &Path) -> Result<ZipIndex, String> {
    let md = std::fs::metadata(zip_path).map_err(|e| format!("zip 不存在或不可读: {} ({})", zip_path.display(), e))?;
    let zip_size = md.len();
    let zip_mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    let f = File::open(zip_path).map_err(|e| format!("打开 zip 失败: {}", e))?;
    let mut ar = ZipArchive::new(f).map_err(|e| format!("不是有效的 zip: {}", e))?;
    let mut entries = BTreeMap::new();
    let mut dirs = Vec::new();
    let mut has_mtime = true;
    for i in 0..ar.len() {
        let file = match ar.by_index_raw(i) { Ok(f) => f, Err(_) => continue };
        let raw_name = match file.name() { Ok(n) => n.to_string(), Err(_) => continue };
        if file.encrypted() {
            return Err(format!("加密 zip 不支持（条目 {} 被加密），已拒绝读取与写入", raw_name));
        }
        let is_dir = file.is_dir() || raw_name.ends_with('/');
        let path = norm(&raw_name);
        if path.is_empty() { continue; }
        if !crate::index::is_safe_rel(&path) { continue; }
        let mtime = match file.last_modified() {
            Some(dt) => timeutil::dos_to_unix(dt.datepart(), dt.timepart()),
            None => { has_mtime = false; 0 }
        };
        let method = format!("{:?}", file.compression());
        entries.insert(path.clone(), ZipEntry {
            path: path.clone(), is_dir, size: file.size(), compressed_size: file.compressed_size(),
            crc32: file.crc32(), mtime, index: i, method,
        });
    }
    // synthesize implicit directories (e.g. "a/b.txt" => "a")
    for p in entries.keys().cloned().collect::<Vec<_>>().iter() {
        let mut cur = p.as_str();
        while let Some(pos) = cur.rfind('/') {
            cur = &cur[..pos];
            if !cur.is_empty() && !entries.contains_key(cur) {
                let d = cur.to_string();
                if !dirs.contains(&d) { dirs.push(d.clone()); }
                entries.insert(d.clone(), ZipEntry { path: d, is_dir: true, size: 0, compressed_size: 0, crc32: 0, mtime: 0, index: usize::MAX, method: "Dir".into() });
            }
        }
    }
    Ok(ZipIndex { zip_path: zip_path.to_string_lossy().to_string(), zip_size, zip_mtime, entries, dirs, has_mtime })
}

#[cfg(test)]
mod tests {
    use crate::index::is_safe_rel;
    #[test]
    fn zip_slip_guard() {
        assert!(is_safe_rel("a/b.txt"));
        assert!(!is_safe_rel("../evil.txt"));
        assert!(!is_safe_rel("a/../../evil.txt"));
        assert!(!is_safe_rel("/abs/evil.txt"));
        assert!(!is_safe_rel("C:/evil.txt"));
    }
}
