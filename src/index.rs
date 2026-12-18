//! Local folder index: fast repeat compares via a directory-mtime signature cache.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LocalEntry {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: i64,
    pub mtime_ns: u128,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crc32: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LocalIndex {
    pub root: String,
    pub signature: String,
    pub entries: BTreeMap<String, LocalEntry>,
    pub dirs: Vec<String>,
    pub skipped: usize,
}

pub fn normalize_rel(p: &str) -> String {
    let s = p.replace('\\', "/");
    s.trim_start_matches("./").trim_start_matches('/').to_string()
}

/// Reject paths that could escape the root (zip-slip guard).
pub fn is_safe_rel(rel: &str) -> bool {
    let r = rel.replace('\\', "/");
    if r.starts_with('/') { return false; }
    if r.len() >= 2 && r.as_bytes()[1] == b':' { return false; }
    for comp in r.split('/') {
        if comp == ".." { return false; }
        if comp.contains('\0') { return false; }
    }
    true
}

pub fn join_rel(root: &Path, rel: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for comp in rel.split('/') {
        if !comp.is_empty() { p.push(comp); }
    }
    p
}

/// Long-path friendly path for Windows.
pub fn win_long(p: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = p.to_string_lossy();
        if s.len() >= 240 && !s.starts_with(r"\\?\") && !s.starts_with(r"\\") {
            let abs = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            let a = abs.to_string_lossy();
            let a = a.strip_prefix(r"\\?\").unwrap_or(&a).to_string();
            return PathBuf::from(format!(r"\\?\{}", a));
        }
    }
    p.to_path_buf()
}

pub fn crc32_file(p: &Path) -> std::io::Result<u32> {
    let mut f = fs::File::open(win_long(p))?;
    let mut h = crc32fast::Hasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 { break; }
        h.update(&buf[..n]);
    }
    Ok(h.finalize())
}

fn mtime_ns(md: &fs::Metadata) -> u128 {
    md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos()).unwrap_or(0)
}

/// Compute a signature for the tree: every directory's mtime + entry count.
/// Cheap enough (directories only) and invalidates whenever a file is added/removed/renamed.
pub fn signature_of(root: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for e in walkdir::WalkDir::new(win_long(root)).follow_links(false).into_iter().filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        !(name == ".sync_zip_rust" || name == ".sync_zip_rust_versions" || name == ".git")
    }) {
        if let Ok(e) = e {
            let md = e.metadata().ok();
            let m = md.as_ref().map(|m| mtime_ns(m)).unwrap_or(0);
            let pth = e.path().to_string_lossy().replace('\\', "/");
            if e.file_type().is_dir() {
                parts.push(format!("D|{}|{}", pth, m));
            } else {
                // include size+mtime_ns so in-place file edits (dir mtime unchanged) invalidate the cache
                let sz = md.as_ref().map(|x| x.len()).unwrap_or(0);
                parts.push(format!("F|{}|{}|{}", pth, sz, m));
            }
        }
    }
    parts.sort();
    let mut h = crc32fast::Hasher::new();
    h.update(parts.join("\n").as_bytes());
    format!("{:08x}#{}", h.finalize(), parts.len())
}

const CACHE_DIR: &str = ".sync_zip_rust";

fn cache_path(root: &Path) -> PathBuf { root.join(CACHE_DIR).join("index.json") }

/// Load index from cache if signature matches, otherwise scan the tree.
pub fn load_or_scan(root: &Path) -> std::io::Result<LocalIndex> {
    Ok(load_or_scan_hit(root)?.0)
}

/// Returns (index, cache_hit). Cache is valid when the directory-mtime signature is unchanged.
pub fn load_or_scan_hit(root: &Path) -> std::io::Result<(LocalIndex, bool)> {
    let sig = signature_of(root);
    if let Ok(txt) = fs::read_to_string(cache_path(root)) {
        if let Ok(idx) = serde_json::from_str::<LocalIndex>(&txt) {
            if idx.signature == sig && idx.root == root.to_string_lossy() {
                return Ok((idx, true));
            }
        }
    }
    let idx = scan(root, sig)?;
    if let Some(dir) = cache_path(root).parent() {
        let _ = fs::create_dir_all(dir);
        if let Ok(txt) = serde_json::to_string(&idx) {
            let _ = atomic_write(&cache_path(root), txt.as_bytes());
        }
    }
    Ok((idx, false))
}

pub fn scan(root: &Path, sig: String) -> std::io::Result<LocalIndex> {
    let mut entries = BTreeMap::new();
    let mut dirs = Vec::new();
    for e in walkdir::WalkDir::new(win_long(root)).follow_links(false).sort_by_file_name() {
        let e = match e { Ok(e) => e, Err(_) => continue };
        let rel = match e.path().strip_prefix(win_long(root).as_path()) {
            Ok(r) => normalize_rel(&r.to_string_lossy()),
            Err(_) => continue,
        };
        if rel.is_empty() { continue; }
        let first = rel.split('/').next().unwrap_or("");
        if first == CACHE_DIR || first == ".sync_zip_rust_versions" || first == ".git" { continue; }
        let md = match e.metadata() { Ok(m) => m, Err(_) => continue };
        let is_dir = md.is_dir();
        if is_dir { dirs.push(rel.clone()); }
        entries.insert(rel.clone(), LocalEntry {
            path: rel, is_dir, size: if is_dir { 0 } else { md.len() },
            mtime: (mtime_ns(&md) / 1_000_000_000) as i64, mtime_ns: mtime_ns(&md), crc32: None,
        });
    }
    Ok(LocalIndex { root: root.to_string_lossy().to_string(), signature: sig, entries, dirs, skipped: 0 })
}

pub fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default()));
    fs::write(&tmp, data)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    match fs::rename(&tmp, path) {
        Ok(_) => Ok(()),
        Err(e) => { let _ = fs::remove_file(&tmp); Err(e) }
    }
}
