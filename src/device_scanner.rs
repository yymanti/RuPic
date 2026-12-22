//! 全设备并发扫描器 + 增量文件监听（notify）

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use rayon::prelude::*;
use walkdir::WalkDir;

use crate::library_db::{LibraryDb, PhotoRecord};
use crate::scanner;
use crate::win_shell;

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub filter_small_images: bool,
    pub min_image_bytes: u64,
    pub min_image_edge: u32,
    pub filter_corrupt_images: bool,
    pub avoid_network_and_cloud: bool,
    pub custom_excluded_dirs: Vec<PathBuf>,
}
const EXCLUDED_DIRS: &[&str] = &[
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "appdata",
    "$recycle.bin",
    "system volume information",
    "recovery",
    "windowsapps",
    "node_modules",
    ".git",
    ".cargo",
    "target",
    "__pycache__",
    ".venv",
    "venv",
];

fn is_excluded_dir(entry: &walkdir::DirEntry, custom_excluded: &[String]) -> bool {
    if !entry.file_type().is_dir() {
        return false;
    }
    if let Some(name) = entry.file_name().to_str() {
        let lower = name.to_ascii_lowercase();
        if EXCLUDED_DIRS.contains(&lower.as_str()) {
            return true;
        }
    }
    if !custom_excluded.is_empty() {
        let path_lower = entry.path().to_string_lossy().to_ascii_lowercase();
        if custom_excluded.iter().any(|ex| path_lower == *ex || path_lower.starts_with(&format!("{ex}\\"))) {
            return true;
        }
    }
    false
}

fn build_record(path: PathBuf, opts: &ScanOptions) -> Option<PhotoRecord> {
    let is_cloud = win_shell::is_cloud_placeholder(&path);
    if opts.avoid_network_and_cloud && (win_shell::is_network_path(&path) || is_cloud) {
        return None;
    }
    let meta = std::fs::metadata(&path).ok()?;
    let file_size = meta.len();
    if opts.filter_small_images && file_size < opts.min_image_bytes {
        return None;
    }
    let modified_ts = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let dir = path.parent()?.to_path_buf();
    let filename = path.file_name()?.to_string_lossy().into_owned();
    let (width, height, taken_ts) = if is_cloud {
        // 云端占位文件不读取文件头，避免触发下载
        (0, 0, modified_ts)
    } else {
        let dims = match crate::image_loader::read_image_dimensions(&path) {
            Ok((w, h)) if w > 0 && h > 0 => (w, h),
            _ => {
                if opts.filter_corrupt_images {
                    return None;
                }
                (0, 0)
            }
        };
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let exif_ts = if matches!(
            ext.as_str(),
            "jpg" | "jpeg" | "tif" | "tiff" | "webp" | "heic" | "heif" | "hif" | "avif"
                | "dng" | "cr2" | "nef" | "arw" | "orf" | "rw2" | "pef" | "raf" | "srw"
        ) {
            crate::image_loader::parse_exif_taken_ts(&path)
        } else {
            None
        };
        (dims.0, dims.1, exif_ts.unwrap_or(modified_ts))
    };
    if opts.filter_small_images
        && width > 0
        && height > 0
        && width < opts.min_image_edge
        && height < opts.min_image_edge
    {
        return None;
    }

    Some(PhotoRecord {
        path,
        dir,
        filename,
        file_size,
        modified_ts,
        taken_ts,
        width,
        height,
    })
}

pub struct DeviceScanner {
    pub scanned_dirs: Arc<AtomicUsize>,
    pub found_images: Arc<AtomicUsize>,
    pub is_running: Arc<AtomicBool>,
    pub is_paused: Arc<AtomicBool>,
    pub stop_flag: Arc<AtomicBool>,
}

impl Default for DeviceScanner {
    fn default() -> Self {
        Self {
            scanned_dirs: Arc::new(AtomicUsize::new(0)),
            found_images: Arc::new(AtomicUsize::new(0)),
            is_running: Arc::new(AtomicBool::new(false)),
            is_paused: Arc::new(AtomicBool::new(false)),
            stop_flag: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl DeviceScanner {
    pub fn start_full_scan(&self, opts: ScanOptions) {
        if self.is_running.swap(true, Ordering::SeqCst) {
            return;
        }
        self.scanned_dirs.store(0, Ordering::Relaxed);
        self.found_images.store(0, Ordering::Relaxed);
        self.is_paused.store(false, Ordering::Relaxed);
        self.stop_flag.store(false, Ordering::Relaxed);

        let scanned_dirs = self.scanned_dirs.clone();
        let found_images = self.found_images.clone();
        let is_running = self.is_running.clone();
        let is_paused = self.is_paused.clone();
        let stop_flag = self.stop_flag.clone();

        thread::spawn(move || {
            let roots = win_shell::list_fixed_drives();
            let mut db = match LibraryDb::open() {
                Ok(d) => d,
                Err(_) => {
                    is_running.store(false, Ordering::SeqCst);
                    return;
                }
            };
            db.prune_excluded(opts.avoid_network_and_cloud);

            let mut candidate_batch: Vec<PathBuf> = Vec::with_capacity(500);
            let custom_excluded_lower: Vec<String> = opts
                .custom_excluded_dirs
                .iter()
                .map(|p| {
                    p.to_string_lossy()
                        .trim_end_matches(['\\', '/'])
                        .to_ascii_lowercase()
                })
                .filter(|s| !s.is_empty())
                .collect();

            for root in roots {
                if stop_flag.load(Ordering::Relaxed) {
                    break;
                }
                let walker = WalkDir::new(&root)
                    .follow_links(false)
                    .into_iter()
                    .filter_entry(|e| !is_excluded_dir(e, &custom_excluded_lower));

                for entry in walker.filter_map(Result::ok) {
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    while is_paused.load(Ordering::Relaxed) {
                        if stop_flag.load(Ordering::Relaxed) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(120));
                    }

                    if entry.file_type().is_dir() {
                        scanned_dirs.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    let path = entry.into_path();
                    if scanner::is_supported_image(&path) {
                        candidate_batch.push(path);
                        if candidate_batch.len() >= 400 {
                            let records: Vec<PhotoRecord> = candidate_batch
                                .par_drain(..)
                                .filter_map(|p| build_record(p, &opts))
                                .collect();
                            found_images.fetch_add(records.len(), Ordering::Relaxed);
                            let _ = db.upsert_batch(&records);
                        }
                    }
                }
            }

            if !candidate_batch.is_empty() && !stop_flag.load(Ordering::Relaxed) {
                let records: Vec<PhotoRecord> = candidate_batch
                    .par_drain(..)
                    .filter_map(|p| build_record(p, &opts))
                    .collect();
                found_images.fetch_add(records.len(), Ordering::Relaxed);
                let _ = db.upsert_batch(&records);
            }

            is_running.store(false, Ordering::SeqCst);
        });
    }

    pub fn toggle_pause(&self) {
        let cur = self.is_paused.load(Ordering::Relaxed);
        self.is_paused.store(!cur, Ordering::Relaxed);
    }

    #[allow(dead_code)]
    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }
}

static LIBRARY_DIRTY: AtomicBool = AtomicBool::new(false);
static WATCHER_STARTED: AtomicBool = AtomicBool::new(false);

pub fn take_library_dirty() -> bool {
    LIBRARY_DIRTY.swap(false, Ordering::AcqRel)
}

pub fn is_path_excluded(path: &Path, custom_excluded_lower: &[String]) -> bool {
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            if let Some(name) = os.to_str() {
                let lower = name.to_ascii_lowercase();
                if EXCLUDED_DIRS.contains(&lower.as_str()) {
                    return true;
                }
            }
        }
    }
    if !custom_excluded_lower.is_empty() {
        let path_lower = path.to_string_lossy().to_ascii_lowercase();
        if custom_excluded_lower
            .iter()
            .any(|ex| path_lower == *ex || path_lower.starts_with(&format!("{ex}\\")))
        {
            return true;
        }
    }
    false
}

/// 启动所有固定盘符的轻量文件系统监听（全局仅启动一次）
pub fn ensure_watchers_started(opts: ScanOptions) {
    if WATCHER_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    for drive in win_shell::list_fixed_drives() {
        start_watcher(drive, opts.clone());
    }
}

/// 启动轻量文件系统监听线程，增量更新 SQLite 图库
pub fn start_watcher(dir: PathBuf, opts: ScanOptions) {
    let custom_excluded_lower: Vec<String> = opts
        .custom_excluded_dirs
        .iter()
        .map(|p| {
            p.to_string_lossy()
                .trim_end_matches(['\\', '/'])
                .to_ascii_lowercase()
        })
        .filter(|s| !s.is_empty())
        .collect();
    thread::spawn(move || {
        use notify::{EventKind, RecursiveMode, Watcher};
        let (tx, rx) = std::sync::mpsc::channel();
        let Ok(mut watcher) = notify::recommended_watcher(move |res| {
            if let Ok(ev) = res {
                let _ = tx.send(ev);
            }
        }) else {
            return;
        };
        if watcher.watch(Path::new(&dir), RecursiveMode::Recursive).is_err() {
            return;
        }
        let Ok(mut db) = LibraryDb::open() else {
            return;
        };
        while let Ok(ev) = rx.recv() {
            for p in ev.paths {
                if is_path_excluded(&p, &custom_excluded_lower)
                    || !scanner::is_supported_image(&p)
                {
                    continue;
                }
                match ev.kind {
                    EventKind::Remove(_) => {
                        db.remove_path(&p);
                        LIBRARY_DIRTY.store(true, Ordering::Release);
                    }
                    EventKind::Create(_) | EventKind::Modify(_) => {
                        if p.is_file() {
                            if let Some(rec) = build_record(p, &opts) {
                                let _ = db.upsert_batch(&[rec]);
                                LIBRARY_DIRTY.store(true, Ordering::Release);
                            }
                        } else {
                            db.remove_path(&p);
                            LIBRARY_DIRTY.store(true, Ordering::Release);
                        }
                    }
                    _ => {}
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_path_excluded_and_dirty_flag() {
        assert!(is_path_excluded(Path::new(r"C:\Windows\System32\a.jpg"), &[]));
        assert!(is_path_excluded(Path::new(r"D:\proj\node_modules\x.png"), &[]));
        assert!(is_path_excluded(
            Path::new(r"D:\Secret\a.jpg"),
            &[r"d:\secret".to_owned()]
        ));
        assert!(!is_path_excluded(Path::new(r"D:\Photos\2025\a.jpg"), &[]));

        LIBRARY_DIRTY.store(false, Ordering::SeqCst);
        assert!(!take_library_dirty());
        LIBRARY_DIRTY.store(true, Ordering::SeqCst);
        assert!(take_library_dirty());
        assert!(!take_library_dirty());
    }
}
