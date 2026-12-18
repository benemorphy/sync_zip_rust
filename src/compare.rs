//! Compare engine: 3-way (base from sidecar state) with move/rename detection.

use crate::filter::is_included;
use crate::index::{crc32_file, join_rel, load_or_scan_hit};
use crate::model::*;
use crate::state;
use crate::zipfs::read_zip_index;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub fn compare(left_dir: &Path, right_zip: &Path, s: &PairSettings) -> Result<CompareResponse, String> {
    let t0 = std::time::Instant::now();
    if !left_dir.is_dir() {
        return Err(format!("左侧文件夹不存在: {}", left_dir.display()));
    }
    let (lidx, hit) = load_or_scan_hit(left_dir).map_err(|e| format!("扫描本地文件夹失败: {}", e))?;
    let zidx = if right_zip.exists() {
        read_zip_index(right_zip)?
    } else {
        crate::zipfs::ZipIndex { zip_path: right_zip.to_string_lossy().to_string(), zip_size: 0, zip_mtime: 0,
            entries: BTreeMap::new(), dirs: vec![], has_mtime: true }
    };
    let st = state::load(left_dir, right_zip);
    let base_empty = BTreeMap::new();
    let base = st.as_ref().map(|x| &x.base).unwrap_or(&base_empty);

    let tol = s.time_tolerance_secs;
    let mut rows: Vec<CompareRow> = Vec::new();
    let mut crc_cache: BTreeMap<String, Option<u32>> = BTreeMap::new();

    let mut all: BTreeSet<String> = BTreeSet::new();
    for k in lidx.entries.keys() { all.insert(k.clone()); }
    for k in zidx.entries.keys() { all.insert(k.clone()); }

    for path in &all {
        let le = lidx.entries.get(path);
        let ze = zidx.entries.get(path);
        let is_dir = le.map(|e| e.is_dir).unwrap_or(false) || ze.map(|e| e.is_dir).unwrap_or(false);
        let is_implicit_dir = ze.map(|e| e.index == usize::MAX).unwrap_or(false) && le.is_none();
        if is_dir {
            if !s.zip.keep_empty_dirs || is_implicit_dir { continue; }
            if !is_included(&s.filter.include, &s.filter.exclude, path, true) { continue; }
            if le.is_some() && ze.is_some() { continue; }
            let cat = if le.is_some() { Category::OnlyLeft } else { Category::OnlyRight };
            let action = if le.is_some() { Action::MkDirRight } else { Action::MkDirLeft };
            rows.push(CompareRow { path: path.clone(), name: base_name(path), is_dir: true,
                left_size: le.map(|e| e.size), left_mtime: le.map(|e| e.mtime),
                right_size: ze.map(|e| e.size), right_mtime: ze.map(|e| e.mtime),
                right_crc: ze.map(|e| e.crc32), right_compressed: ze.map(|e| e.compressed_size),
                category: cat, action, note: "空目录".into(), move_to: None });
            continue;
        }
        if !is_included(&s.filter.include, &s.filter.exclude, path, false) { continue; }
        let be = base.get(path);
        let (cat, action, note) = match (le, ze) {
            (Some(l), Some(z)) => {
                let l_size = l.size; let r_size = z.size; let l_mt = l.mtime; let r_mt = z.mtime;
                let time_close = (l_mt - r_mt).abs() <= tol;
                let equal = match s.compare_variant {
                    CompareVariant::Size => l_size == r_size,
                    CompareVariant::TimeSize => l_size == r_size && time_close,
                    CompareVariant::Content => {
                        if l_size != r_size { false } else {
                            let lc = *crc_cache.entry(path.clone()).or_insert_with(|| crc32_file(&join_rel(left_dir, path)).ok());
                            lc.map(|c| c == z.crc32).unwrap_or(false)
                        }
                    }
                };
                if equal {
                    (Category::Equal, Action::None, String::new())
                } else {
                    let (l_chg, r_chg) = match be {
                        Some(b) => {
                            let lc = b.size != l_size || (b.mtime - l_mt).abs() > tol;
                            let rc = b.size != r_size || (b.mtime - r_mt).abs() > tol;
                            (lc, rc)
                        }
                        None => (true, true),
                    };
                    if be.is_some() && l_chg && !r_chg {
                        (Category::LeftNewer, act_newer(true, s), "按基线：仅左侧变化".into())
                    } else if be.is_some() && r_chg && !l_chg {
                        (Category::RightNewer, act_newer(false, s), "按基线：仅右侧变化".into())
                    } else if be.is_some() {
                        (Category::Conflict, act_conflict(s), "两侧均有变化".into())
                    } else if l_mt > r_mt + tol {
                        (Category::LeftNewer, act_newer(true, s), String::new())
                    } else if r_mt > l_mt + tol {
                        (Category::RightNewer, act_newer(false, s), String::new())
                    } else {
                        (Category::Conflict, act_conflict(s), "时间相同但内容不同".into())
                    }
                }
            }
            (Some(l), None) => {
                if let Some(_b) = be {
                    // existed in base and now missing on right => deleted on right
                    let a = match s.sync_variant { SyncVariant::Mirror | SyncVariant::Update => Action::CopyL2R, _ => Action::DeleteLeft };
                    let note = if a == Action::DeleteLeft { "右侧已删除（传播删除）".into() } else { "右侧缺失，重新复制".into() };
                    (Category::OnlyLeft, a, note)
                } else {
                    let _ = l;
                    (Category::OnlyLeft, Action::CopyL2R, String::new())
                }
            }
            (None, Some(z)) => {
                if let Some(_b) = be {
                    let a = match s.sync_variant {
                        SyncVariant::Mirror => Action::DeleteRight,
                        SyncVariant::Update => Action::None, // 更新模式：不删除 zip 多余条目，也不拉回本地
                        _ => Action::DeleteRight };
                    let note = match (s.sync_variant.clone(), &a) {
                        (SyncVariant::Update, _) => "更新模式：右侧多余条目保持不动".to_string(),
                        (_, Action::DeleteRight) => "左侧已删除（传播删除）".to_string(),
                        _ => "左侧缺失，恢复".to_string(),
                    };
                    (Category::OnlyRight, a, note)
                } else {
                    let _ = z;
                    let a = match s.sync_variant { SyncVariant::Mirror => Action::DeleteRight, SyncVariant::Update => Action::None, _ => Action::CopyR2L };
                    let note = match &a {
                        Action::DeleteRight => "仅右侧存在（镜像左侧）".to_string(),
                        Action::None => "更新模式：仅右侧存在，保持不动".to_string(),
                        _ => String::new(),
                    };
                    (Category::OnlyRight, a, note)
                }
            }
            (None, None) => continue,
        };
        rows.push(CompareRow {
            path: path.clone(), name: base_name(path), is_dir: false,
            left_size: le.map(|e| e.size), left_mtime: le.map(|e| e.mtime),
            right_size: ze.map(|e| e.size), right_mtime: ze.map(|e| e.mtime),
            right_crc: ze.map(|e| e.crc32), right_compressed: ze.map(|e| e.compressed_size),
            category: cat, action, note, move_to: None,
        });
    }

    // ---------- move / rename detection ----------
    // (size, crc) signature match between a path that vanished from one side and a new path on the other side.
        let mut sig_left: BTreeMap<(u64, u32), Vec<String>> = BTreeMap::new(); // candidates in local (new names)
    for r in rows.iter() {
        if r.is_dir { continue; }
        let in_zip = r.right_size.is_some();
        let in_left = r.left_size.is_some();
        let be = base.get(&r.path).is_some();
        if in_left && !in_zip && !be {
            // new path on left (left moved a->b)
            if let (Some(sz), Some(crc)) = (r.left_size, local_crc(left_dir, &r.path)) {
                sig_left.entry((sz, crc)).or_default().push(r.path.clone());
            }
        }
    }
    let mut left_candidates: BTreeMap<(u64, u32), String> = BTreeMap::new();
    for r in rows.iter() {
        if r.is_dir { continue; }
        let in_zip = r.right_size.is_some();
        let in_left = r.left_size.is_some();
        let be = base.get(&r.path).is_some();
        if in_zip && !in_left && be {
            if let (Some(sz), Some(crc)) = (r.right_size, r.right_crc) {
                left_candidates.insert((sz, crc), r.path.clone());
            }
        }
    }
    let mut consumed: BTreeSet<String> = BTreeSet::new();
    let mut moves: Vec<(String, String, bool)> = Vec::new(); // (old_path, new_path, left_side_moved)
    for (sig, old_path) in left_candidates.iter() {
        if let Some(news) = sig_left.get(sig) {
            for newp in news {
                if consumed.contains(newp) { continue; }
                consumed.insert(newp.clone());
                moves.push((old_path.clone(), newp.clone(), true));
                break;
            }
        }
    }
    // right-side rename: old exists on left with base, new path exists only in zip without base
    let mut right_candidates: BTreeMap<(u64, u32), String> = BTreeMap::new();
    let mut new_in_right: BTreeMap<(u64, u32), String> = BTreeMap::new();
    for r in rows.iter() {
        if r.is_dir { continue; }
        let in_zip = r.right_size.is_some();
        let in_left = r.left_size.is_some();
        let be = base.get(&r.path).is_some();
        if in_left && !in_zip && be {
            if let (Some(sz), Some(crc)) = (r.left_size, local_crc(left_dir, &r.path)) {
                right_candidates.insert((sz, crc), r.path.clone());
            }
        }
        if in_zip && !in_left && !be {
            if let (Some(sz), Some(crc)) = (r.right_size, r.right_crc) {
                new_in_right.insert((sz, crc), r.path.clone());
            }
        }
    }
    for (sig, old_path) in right_candidates.iter() {
        if consumed.contains(old_path) { continue; }
        if let Some(newp) = new_in_right.get(sig) {
            if consumed.contains(newp) { continue; }
            consumed.insert(newp.clone());
            moves.push((old_path.clone(), newp.clone(), false));
        }
    }
    for (old_path, new_path, left_moved) in moves {
        let mut found_old = false; let mut found_new = false;
        for r in rows.iter_mut() {
            if r.path == old_path {
                found_old = true;
                if left_moved {
                    r.category = Category::MovedLeftToRight;
                    r.action = Action::RenameL2R; // zip: raw-copy old -> new
                    r.move_to = Some(new_path.clone());
                    r.note = format!("移动/重命名（本地侧）: {} → {}", old_path, new_path);
                } else {
                    r.category = Category::MovedRightToLeft;
                    r.action = Action::RenameR2L; // local: rename old -> new
                    r.move_to = Some(new_path.clone());
                    r.note = format!("移动/重命名（zip 侧）: {} → {}", old_path, new_path);
                }
            } else if r.path == new_path {
                found_new = true;
                r.category = if left_moved { Category::MovedLeftToRight } else { Category::MovedRightToLeft };
                r.action = Action::None;
                r.note = format!("移动的目标位置（来自 {}）", old_path);
            }
        }
        let _ = (found_old, found_new);
    }

    let mut summary = CompareSummary::default();
    summary.total = rows.len();
    for r in rows.iter() {
        match r.category {
            Category::Equal => summary.equal += 1,
            Category::OnlyLeft => summary.only_left += 1,
            Category::OnlyRight => summary.only_right += 1,
            Category::LeftNewer => summary.left_newer += 1,
            Category::RightNewer => summary.right_newer += 1,
            Category::Conflict | Category::TypeMismatch => summary.conflict += 1,
            Category::MovedLeftToRight | Category::MovedRightToLeft => summary.moves += 1,
        }
    }
    rows.sort_by(|a, b| a.path.cmp(&b.path));

    Ok(CompareResponse {
        left: left_dir.to_string_lossy().to_string(),
        right: right_zip.to_string_lossy().to_string(),
        rows, summary,
        left_entries: lidx.entries.len(),
        right_entries: zidx.entries.len(),
        zip_size: zidx.zip_size,
        index_hits: if hit { 1 } else { 0 },
        index_misses: if hit { 0 } else { 1 },
        elapsed_ms: t0.elapsed().as_millis(),
        state_found: st.is_some(),
        drive_hint: crate::usb::drive_hint(right_zip),
    })
}

fn local_crc(left_dir: &Path, rel: &str) -> Option<u32> {
    crc32_file(&join_rel(left_dir, rel)).ok()
}

fn base_name(p: &str) -> String {
    p.rsplit('/').next().unwrap_or(p).to_string()
}

fn act_newer(left_newer: bool, s: &PairSettings) -> Action {
    match s.sync_variant {
        SyncVariant::Mirror => Action::CopyL2R,
        // Update: only left new/updated files are written to zip; never copy zip -> local
        SyncVariant::Update => if left_newer { Action::CopyL2R } else { Action::None },
        _ => if left_newer { Action::CopyL2R } else { Action::CopyR2L },
    }
}

fn act_conflict(s: &PairSettings) -> Action {
    match s.conflict_policy {
        ConflictPolicy::PreferLeft => Action::CopyL2R,
        ConflictPolicy::PreferRight => Action::CopyR2L,
        ConflictPolicy::KeepBoth => Action::Conflict,
        ConflictPolicy::Skip => Action::Conflict,
    }
}
