use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use rayon::prelude::*;

/// Per-directory stats: (total_size, file_count)
type DirStats = HashMap<PathBuf, (u64, u64)>;

/// Recursive scan result: for each directory, stores its direct children stats.
/// Key = parent dir, Value = { child_path -> (size, count) }
#[derive(Debug, Clone, Default)]
pub struct ScanResult {
    pub dir_children: HashMap<PathBuf, DirStats>,
    pub truncated: bool,
}

pub struct ScanHandle {
    pub cancel: Arc<AtomicBool>,
    pub progress_count: Arc<AtomicU64>,
    pub partial: Arc<Mutex<ScanResult>>,
    pub finished: Arc<AtomicBool>,
    pub error: Arc<Mutex<Option<String>>>,
}

impl ScanHandle {
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn progress(&self) -> u64 {
        self.progress_count.load(Ordering::Relaxed)
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> Option<ScanResult> {
        self.partial.lock().ok().map(|r| r.clone())
    }

    pub fn take_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|mut e| e.take())
    }
}

pub fn start_scan(roots: Vec<PathBuf>, hard_cap: u64) -> ScanHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let progress_count = Arc::new(AtomicU64::new(0));
    let partial = Arc::new(Mutex::new(ScanResult::default()));
    let finished = Arc::new(AtomicBool::new(false));
    let error = Arc::new(Mutex::new(None));

    let handle = ScanHandle {
        cancel: cancel.clone(),
        progress_count: progress_count.clone(),
        partial: partial.clone(),
        finished: finished.clone(),
        error: error.clone(),
    };

    thread::spawn(move || {
        match scan_parallel(&roots, hard_cap, &cancel, &progress_count, &partial) {
            Ok(()) => {}
            Err(e) => {
                if let Ok(mut err) = error.lock() {
                    *err = Some(e);
                }
            }
        }
        finished.store(true, Ordering::Relaxed);
    });

    handle
}

fn scan_parallel(
    roots: &[PathBuf],
    hard_cap: u64,
    cancel: &AtomicBool,
    progress: &AtomicU64,
    partial: &Arc<Mutex<ScanResult>>,
) -> Result<(), String> {
    // Deduplicate and normalize roots
    let mut norm_roots = Vec::new();
    for r in roots {
        let nr = dunce_normalize(&r.canonicalize().unwrap_or_else(|_| r.clone()));
        if !norm_roots.contains(&nr) {
            norm_roots.push(nr);
        }
    }

    for root in &norm_roots {
        if cancel.load(Ordering::Relaxed) { break; }

        // Phase 1: list top-level children
        let top_children = match list_dir_entries(root) {
            Some(entries) => entries,
            None => continue,
        };

        // Seed partial result with root immediately
        if let Ok(mut p) = partial.lock() {
            p.dir_children.entry(root.clone()).or_default();
        }

        // Phase 2: scan each top-level child in parallel
        let shared_result = Arc::new(Mutex::new(HashMap::<PathBuf, DirStats>::new()));
        let shared_root_children = Arc::new(Mutex::new(DirStats::new()));

        top_children.par_iter().for_each(|(child_path, is_dir)| {
            if cancel.load(Ordering::Relaxed) { return; }
            if progress.load(Ordering::Relaxed) >= hard_cap { return; }

            if *is_dir {
                // Recursively scan this subtree
                let mut local_dirs: HashMap<PathBuf, DirStats> = HashMap::new();
                let (size, count) = scan_dir_recursive(
                    child_path, cancel, progress, hard_cap,
                    &mut local_dirs, partial, root,
                );

                // Add child stats to root's children
                if let Ok(mut rc) = shared_root_children.lock() {
                    let entry = rc.entry(child_path.clone()).or_insert((0, 0));
                    entry.0 += size;
                    entry.1 += count;
                }

                // Merge local_dirs into shared
                if let Ok(mut sr) = shared_result.lock() {
                    for (dir, children) in local_dirs {
                        let entry = sr.entry(dir).or_default();
                        for (cp, (s, c)) in children {
                            let e = entry.entry(cp).or_insert((0, 0));
                            e.0 += s;
                            e.1 += c;
                        }
                    }
                }
            } else {
                // Single file at root level
                let fsize = std::fs::metadata(child_path).map(|m| m.len()).unwrap_or(0);
                progress.fetch_add(1, Ordering::Relaxed);
                if let Ok(mut rc) = shared_root_children.lock() {
                    let entry = rc.entry(child_path.clone()).or_insert((0, 0));
                    entry.0 += fsize;
                    entry.1 += 1;
                }
            }
        });

        // Merge everything into partial result
        // Clone from Arc<Mutex> to avoid lifetime issues
        let root_children_snapshot = shared_root_children.lock()
            .map(|rc| rc.clone()).unwrap_or_default();
        let result_snapshot = shared_result.lock()
            .map(|sr| sr.clone()).unwrap_or_default();

        if let Ok(mut p) = partial.lock() {
            let root_entry = p.dir_children.entry(root.clone()).or_default();
            for (k, v) in &root_children_snapshot {
                let e = root_entry.entry(k.clone()).or_insert((0, 0));
                e.0 = v.0;
                e.1 = v.1;
            }
            for (dir, children) in &result_snapshot {
                let entry = p.dir_children.entry(dir.clone()).or_default();
                for (cp, (s, c)) in children {
                    let e = entry.entry(cp.clone()).or_insert((0, 0));
                    e.0 = *s;
                    e.1 = *c;
                }
            }
            p.truncated = progress.load(Ordering::Relaxed) >= hard_cap;
        }
    }

    Ok(())
}

/// Recursively scan a directory, returning (total_size, total_count).
/// Populates `local_dirs` with children stats for each subdirectory.
/// Flushes to `partial` periodically for streaming.
fn scan_dir_recursive(
    dir: &Path,
    cancel: &AtomicBool,
    progress: &AtomicU64,
    hard_cap: u64,
    local_dirs: &mut HashMap<PathBuf, DirStats>,
    partial: &Arc<Mutex<ScanResult>>,
    scan_root: &Path,
) -> (u64, u64) {
    if cancel.load(Ordering::Relaxed) || progress.load(Ordering::Relaxed) >= hard_cap {
        return (0, 0);
    }

    let entries = match list_dir_entries(dir) {
        Some(e) => e,
        None => return (0, 0),
    };

    let mut total_size: u64 = 0;
    let mut total_count: u64 = 0;
    let mut children_stats = DirStats::new();

    for (child_path, is_dir) in &entries {
        if cancel.load(Ordering::Relaxed) || progress.load(Ordering::Relaxed) >= hard_cap {
            break;
        }

        if *is_dir {
            let (sub_size, sub_count) = scan_dir_recursive(
                child_path, cancel, progress, hard_cap,
                local_dirs, partial, scan_root,
            );
            total_size += sub_size;
            total_count += sub_count;
            if sub_size > 0 || sub_count > 0 {
                children_stats.insert(child_path.clone(), (sub_size, sub_count));
            }
        } else {
            let fsize = std::fs::metadata(child_path).map(|m| m.len()).unwrap_or(0);
            total_size += fsize;
            total_count += 1;
            children_stats.insert(child_path.clone(), (fsize, 1));

            let count = progress.fetch_add(1, Ordering::Relaxed) + 1;

            // Periodic flush to partial for streaming
            if count % 5000 == 0 {
                flush_dir_to_partial(partial, dir, &children_stats);
            }
        }
    }

    // Store this dir's children
    if !children_stats.is_empty() {
        local_dirs.insert(dir.to_path_buf(), children_stats.clone());

        // Flush periodically
        let count = progress.load(Ordering::Relaxed);
        if count % 3000 < 100 {
            flush_dir_to_partial(partial, dir, &children_stats);
        }
    }

    (total_size, total_count)
}

fn flush_dir_to_partial(
    partial: &Arc<Mutex<ScanResult>>,
    dir: &Path,
    children: &DirStats,
) {
    if let Ok(mut p) = partial.try_lock() {
        let entry = p.dir_children.entry(dir.to_path_buf()).or_default();
        for (cp, (s, c)) in children {
            let e = entry.entry(cp.clone()).or_insert((0, 0));
            e.0 = *s;
            e.1 = *c;
        }
    }
    // If lock is contended, skip this flush (non-blocking)
}

fn list_dir_entries(dir: &Path) -> Option<Vec<(PathBuf, bool)>> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut entries = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let is_dir = entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
        entries.push((path, is_dir));
    }
    Some(entries)
}

fn dunce_normalize(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if s.starts_with(r"\\?\") {
        PathBuf::from(&s[4..])
    } else {
        p.to_path_buf()
    }
}
