//! 缩略图磁盘缓存（%APPDATA%\RuPic\thumbs\<hash>.jpg）

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use image::codecs::jpeg::JpegEncoder;
use image::{ColorType, ImageReader};

fn cache_dir() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(base).join("RuPic").join("thumbs"))
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn thumb_cache_path(source: &Path) -> Option<PathBuf> {
    let meta = std::fs::metadata(source).ok()?;
    let size = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key = format!("{}|{}|{}", source.to_string_lossy(), mtime, size);
    let hash = fnv1a_64(key.as_bytes());
    Some(cache_dir()?.join(format!("{hash:016x}.jpg")))
}

pub fn load(source: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let path = thumb_cache_path(source)?;
    if !path.is_file() {
        return None;
    }
    let img = ImageReader::open(path).ok()?.decode().ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some((w, h, img.into_raw()))
}

pub fn save(source: &Path, width: u32, height: u32, rgba: &[u8]) {
    let Some(path) = thumb_cache_path(source) else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for px in rgba.chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    if let Ok(file) = std::fs::File::create(path) {
        let mut enc = JpegEncoder::new_with_quality(file, 82);
        let _ = enc.encode(&rgb, width, height, ColorType::Rgb8.into());
    }
}
