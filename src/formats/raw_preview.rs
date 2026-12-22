//! 相机 RAW 内嵌预览解码器（DNG / CR2 / CR3 / NEF / ARW / ORF / RW2 / PEF / RAF / SRW）
//! 在字节流中快速定位最大分辨率的内嵌 JPEG 预览图，失败时回退至 Windows WIC 或 TIFF 解码器。

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use image::{DynamicImage, ImageFormat};

pub fn is_raw_ext(ext: &str) -> bool {
    matches!(
        ext,
        "dng" | "cr2" | "cr3" | "nef" | "arw" | "orf" | "rw2" | "pef" | "raf" | "srw"
    )
}

/// 在 JPEG 字节切片中解析 SOF 帧头获取 (width, height)
fn parse_jpeg_sof(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 3 < data.len() {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < data.len() && data[i] == 0xFF {
            i += 1;
        }
        if i >= data.len() {
            break;
        }
        let marker = data[i];
        i += 1;
        // 独立标记或结束标记
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if i + 1 >= data.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([data[i], data[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > data.len() {
            break;
        }
        // SOF0 / SOF1 / SOF2
        if matches!(marker, 0xC0 | 0xC1 | 0xC2) && seg_len >= 7 {
            let h = u16::from_be_bytes([data[i + 3], data[i + 4]]) as u32;
            let w = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
            if w > 0 && h > 0 {
                return Some((w, h));
            }
            return None;
        }
        i += seg_len;
    }
    None
}

/// 在字节流中查找最大分辨率的合法内嵌 JPEG 切片范围
fn find_largest_embedded_jpeg(data: &[u8]) -> Option<(usize, usize, u32, u32)> {
    let mut best: Option<(usize, usize, u32, u32)> = None;
    let mut best_area: u64 = 0;

    let mut pos = 0;
    while pos + 4 < data.len() {
        let Some(rel) = data[pos..].windows(3).position(|w| w == [0xFF, 0xD8, 0xFF]) else {
            break;
        };
        let start = pos + rel;
        let slice = &data[start..];

        if let Some((w, h)) = parse_jpeg_sof(slice) {
            let area = (w as u64) * (h as u64);
            if w >= 160 && h >= 120 && area > best_area {
                // 从后向前查找 EOI (0xFF 0xD9) 作为候选结尾（上限限制 16 MB 防止跨段误吞）
                let search_end = (start + 16 * 1024 * 1024).min(data.len());
                if let Some(eoi_rel) = data[start + 2..search_end]
                    .windows(2)
                    .position(|w| w == [0xFF, 0xD9])
                {
                    let end = start + 2 + eoi_rel + 2;
                    best = Some((start, end, w, h));
                    best_area = area;
                }
            }
        }
        pos = start + 3;
    }

    best
}

fn read_prefix(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| format!("无法打开 RAW 文件: {e}"))?;
    let mut buf = Vec::new();
    file.take(max_bytes as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取 RAW 文件失败: {e}"))?;
    Ok(buf)
}

pub fn read_raw_dimensions(path: &Path) -> Result<(u32, u32), String> {
    // 优先使用 Windows WIC 快速读取尺寸
    if let Ok(dims) = crate::win_wic::read_dimensions_wic(path) {
        return Ok(dims);
    }
    // 尝试内嵌 JPEG 的 SOF 尺寸
    if let Ok(buf) = read_prefix(path, 24 * 1024 * 1024) {
        if let Some((_s, _e, w, h)) = find_largest_embedded_jpeg(&buf) {
            return Ok((w, h));
        }
    }
    // 最后尝试 TIFF 头（DNG / CR2 / NEF 等基于 TIFF 容器）
    if let Ok(file) = File::open(path) {
        if let Ok(dec) = tiff::decoder::Decoder::new(BufReader::new(file)) {
            let mut dec = dec.with_limits(tiff::decoder::Limits::unlimited());
            if let Ok(dims) = dec.dimensions() {
                if dims.0 > 0 && dims.1 > 0 {
                    return Ok(dims);
                }
            }
        }
    }
    Err("无法读取 RAW 图像尺寸".to_owned())
}

pub fn decode_raw_preview(path: &Path) -> Result<DynamicImage, String> {
    if let Ok(buf) = read_prefix(path, 24 * 1024 * 1024) {
        if let Some((start, end, _w, _h)) = find_largest_embedded_jpeg(&buf) {
            if let Ok(img) =
                image::load_from_memory_with_format(&buf[start..end], ImageFormat::Jpeg)
            {
                return Ok(img);
            }
        }
    }

    // 回退给 Windows WIC 原生解码（若系统已安装 Raw Image Extension）
    if let Ok((w, h, rgba, _, _)) = crate::win_wic::decode_image_wic(path, 0) {
        if let Some(img) = image::RgbaImage::from_raw(w, h, rgba) {
            return Ok(DynamicImage::ImageRgba8(img));
        }
    }

    Err("未能从 RAW 文件提取内嵌预览图".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn test_raw_embedded_jpeg_preview() {
        // 生成一个合法 200x150 JPEG 并包裹在模拟 RAW 字节流中
        let sample = RgbImage::from_pixel(200, 150, Rgb([180, 90, 40]));
        let mut jpeg_bytes = Vec::new();
        sample
            .write_to(&mut std::io::Cursor::new(&mut jpeg_bytes), ImageFormat::Jpeg)
            .expect("encode jpeg");

        let mut fake_raw = vec![0x49, 0x49, 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00];
        fake_raw.extend_from_slice(&[0u8; 64]);
        fake_raw.extend_from_slice(&jpeg_bytes);
        fake_raw.extend_from_slice(&[0u8; 32]);

        let mut path = std::env::temp_dir();
        path.push("rupic_unit_test_sample.cr2");
        std::fs::write(&path, &fake_raw).expect("write temp raw");

        let decoded = decode_raw_preview(&path).expect("decode_raw_preview");
        assert_eq!(decoded.width(), 200);
        assert_eq!(decoded.height(), 150);

        let _ = std::fs::remove_file(path);
    }
}
