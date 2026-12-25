use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

/// 支持的图片扩展名（含多页 TIFF、SVG、PSD、JXL、HEIC/AVIF、HDR/EXR 与主流相机 RAW 内嵌预览）
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "gif", "bmp", "ico", "cur", "tga", "qoi", "tif", "tiff",
    "pnm", "pbm", "pgm", "ppm", "pam", "hdr", "exr", "dds", "ff", "svg", "svgz", "psd", "jxl",
    "heic", "heif", "hif", "avif", "jxr", "wdp", "hdp", "dng", "cr2", "cr3", "nef", "arw",
    "orf", "rw2", "pef", "raf", "srw",
];

pub fn is_supported_image(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let lower = ext.to_ascii_lowercase();
    SUPPORTED_EXTENSIONS.contains(&lower.as_str())
}

/// 自然序比较：让 `img2.jpg` 排在 `img10.jpg` 前面
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();

    while ai.peek().is_some() && bi.peek().is_some() {
        let ac = *ai.peek().unwrap();
        let bc = *bi.peek().unwrap();

        if ac.is_ascii_digit() && bc.is_ascii_digit() {
            let mut an = String::new();
            while let Some(&c) = ai.peek() {
                if c.is_ascii_digit() {
                    an.push(c);
                    ai.next();
                } else {
                    break;
                }
            }
            let mut bn = String::new();
            while let Some(&c) = bi.peek() {
                if c.is_ascii_digit() {
                    bn.push(c);
                    bi.next();
                } else {
                    break;
                }
            }
            let at = an.trim_start_matches('0');
            let bt = bn.trim_start_matches('0');
            let cmp = at.len().cmp(&bt.len()).then_with(|| at.cmp(bt));
            if cmp != Ordering::Equal {
                return cmp;
            }
        } else {
            let cmp = ac.to_lowercase().cmp(bc.to_lowercase());
            if cmp != Ordering::Equal {
                return cmp;
            }
            ai.next();
            bi.next();
        }
    }

    ai.count().cmp(&bi.count())
}

/// 递归扫描时跳过的重型系统/构建/缓存目录
pub const SKIP_RECURSIVE_DIRS: &[&str] = &[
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

/// 扫描目录下的支持图片文件，按路径自然序排列
pub fn scan_directory(dir: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    scan_directory_cancellable(dir, recursive, &cancel, |mut batch| {
        files.append(&mut batch);
    });
    files.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    files
}

/// 可取消、分批流式输出的支持图片扫描（避免点击 C 盘等大目录时界面卡死）
pub fn scan_directory_cancellable(
    dir: &Path,
    recursive: bool,
    cancel: &std::sync::atomic::AtomicBool,
    mut on_batch: impl FnMut(Vec<PathBuf>),
) {
    use std::sync::atomic::Ordering;
    let mut walker = WalkDir::new(dir).follow_links(false);
    if !recursive {
        walker = walker.max_depth(1);
    }

    let mut batch = Vec::with_capacity(200);
    let iter = walker.into_iter().filter_entry(|e| {
        if !recursive || e.depth() == 0 || !e.file_type().is_dir() {
            return true;
        }
        let Some(name) = e.file_name().to_str() else {
            return true;
        };
        !SKIP_RECURSIVE_DIRS.contains(&name.to_ascii_lowercase().as_str())
    });

    for entry in iter.filter_map(Result::ok) {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if entry.file_type().is_file() {
            let p = entry.into_path();
            if is_supported_image(&p) {
                batch.push(p);
                if batch.len() >= 200 {
                    on_batch(std::mem::take(&mut batch));
                }
            }
        }
    }
    if !batch.is_empty() && !cancel.load(Ordering::Relaxed) {
        on_batch(batch);
    }
}

/// 按指定规则对图片列表排序
pub fn sort_files(files: &mut [PathBuf], sort: crate::config::SortBy) {
    use crate::config::SortBy;
    match sort {
        SortBy::NameAsc => {
            files.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
        }
        SortBy::NameDesc => {
            files.sort_by(|a, b| natural_cmp(&b.to_string_lossy(), &a.to_string_lossy()));
        }
        SortBy::DateDesc | SortBy::DateAsc => {
            let mut keyed: Vec<(std::time::SystemTime, PathBuf)> = files
                .iter()
                .map(|p| {
                    let t = std::fs::metadata(p)
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    (t, p.clone())
                })
                .collect();
            keyed.sort_by(|a, b| {
                let c = if sort == SortBy::DateDesc {
                    b.0.cmp(&a.0)
                } else {
                    a.0.cmp(&b.0)
                };
                c.then_with(|| natural_cmp(&a.1.to_string_lossy(), &b.1.to_string_lossy()))
            });
            for (dst, (_, src)) in files.iter_mut().zip(keyed.into_iter()) {
                *dst = src;
            }
        }
        SortBy::SizeDesc | SortBy::SizeAsc => {
            let mut keyed: Vec<(u64, PathBuf)> = files
                .iter()
                .map(|p| {
                    let sz = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                    (sz, p.clone())
                })
                .collect();
            keyed.sort_by(|a, b| {
                let c = if sort == SortBy::SizeDesc {
                    b.0.cmp(&a.0)
                } else {
                    a.0.cmp(&b.0)
                };
                c.then_with(|| natural_cmp(&a.1.to_string_lossy(), &b.1.to_string_lossy()))
            });
            for (dst, (_, src)) in files.iter_mut().zip(keyed.into_iter()) {
                *dst = src;
            }
        }
    }
}

/// 列出当前目录下的直接子目录（忽略隐藏/点开头目录），按自然序排列
pub fn list_subdirectories(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| !n.starts_with('.'))
        })
        .collect();
    dirs.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    dirs
}

/// 快速检测目录（直接子文件）是否包含至少一张支持的图片
pub fn dir_has_supported_images(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.filter_map(Result::ok) {
        if entry.file_type().is_ok_and(|t| t.is_file()) && is_supported_image(&entry.path()) {
            return true;
        }
    }
    false
}

/// 递归检测目录及其任意子目录中是否包含至少一张支持的图片（跳过重型系统/缓存目录）
pub fn dir_contains_any_supported_image_recursive(dir: &Path) -> bool {
    const SKIP: &[&str] = &[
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
    let walker = WalkDir::new(dir)
        .follow_links(false)
        .max_depth(8)
        .into_iter()
        .filter_entry(|e| {
            if !e.file_type().is_dir() {
                return true;
            }
            let Some(name) = e.file_name().to_str() else {
                return true;
            };
            !SKIP.contains(&name.to_ascii_lowercase().as_str())
        });
    for entry in walker.filter_map(Result::ok) {
        if entry.file_type().is_file() && is_supported_image(entry.path()) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_supported_extensions() {
        assert!(is_supported_image(Path::new("a.JPG")));
        assert!(is_supported_image(Path::new("scan.tif")));
        assert!(is_supported_image(Path::new("scan.TIFF")));
        assert!(is_supported_image(Path::new("icon.svg")));
        assert!(is_supported_image(Path::new("design.psd")));
        assert!(is_supported_image(Path::new("photo.heic")));
        assert!(is_supported_image(Path::new("photo.avif")));
        assert!(is_supported_image(Path::new("photo.jxl")));
        assert!(is_supported_image(Path::new("render.exr")));
        assert!(is_supported_image(Path::new("env.hdr")));
        assert!(is_supported_image(Path::new("raw.dng")));
        assert!(is_supported_image(Path::new("raw.cr2")));
        assert!(is_supported_image(Path::new("raw.nef")));
        assert!(is_supported_image(Path::new("raw.arw")));
        assert!(!is_supported_image(Path::new("notes.txt")));
    }

    #[test]
    fn test_natural_cmp() {
        assert_eq!(natural_cmp("img2.jpg", "img10.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("IMG_001.png", "img_2.png"), Ordering::Less);
        assert_eq!(natural_cmp("a.tif", "a.tif"), Ordering::Equal);
    }
}
