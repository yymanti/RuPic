//! 纯 Rust JPEG XL (.jxl) 解码器（基于 jxl-oxide）

use std::path::Path;

use image::{DynamicImage, RgbaImage};
use jxl_oxide::JxlImage;

/// 快速读取 JXL 图像头尺寸（不执行完整像素解码）
pub fn read_jxl_dimensions(path: &Path) -> Result<(u32, u32), String> {
    let image = JxlImage::builder()
        .open(path)
        .map_err(|e| format!("无法打开 JXL 文件: {e}"))?;
    let w = image.width();
    let h = image.height();
    if w == 0 || h == 0 {
        return Err("JXL 图像尺寸为 0".to_owned());
    }
    Ok((w, h))
}

/// 解码 JXL 第一帧为 RGBA8 DynamicImage
pub fn decode_jxl(path: &Path) -> Result<DynamicImage, String> {
    let image = JxlImage::builder()
        .open(path)
        .map_err(|e| format!("无法打开 JXL 文件: {e}"))?;
    let render = image
        .render_frame(0)
        .map_err(|e| format!("JXL 解码失败: {e}"))?;
    let fb = render.image_all_channels();
    let w = fb.width() as u32;
    let h = fb.height() as u32;
    let ch = fb.channels();
    let buf = fb.buf();
    let pixel_count = (w as usize)
        .checked_mul(h as usize)
        .ok_or_else(|| "JXL 图像尺寸溢出".to_owned())?;

    let to_u8 = |v: f32| -> u8 {
        if !v.is_finite() {
            return 0;
        }
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    };

    let mut out = vec![255u8; pixel_count * 4];
    match ch {
        1 => {
            for i in 0..pixel_count {
                let g = to_u8(buf[i]);
                let o = i * 4;
                out[o] = g;
                out[o + 1] = g;
                out[o + 2] = g;
                out[o + 3] = 255;
            }
        }
        2 => {
            for i in 0..pixel_count {
                let g = to_u8(buf[i * 2]);
                let a = to_u8(buf[i * 2 + 1]);
                let o = i * 4;
                out[o] = g;
                out[o + 1] = g;
                out[o + 2] = g;
                out[o + 3] = a;
            }
        }
        3 => {
            for i in 0..pixel_count {
                let o = i * 4;
                out[o] = to_u8(buf[i * 3]);
                out[o + 1] = to_u8(buf[i * 3 + 1]);
                out[o + 2] = to_u8(buf[i * 3 + 2]);
                out[o + 3] = 255;
            }
        }
        _ if ch >= 4 => {
            for i in 0..pixel_count {
                let o = i * 4;
                out[o] = to_u8(buf[i * ch]);
                out[o + 1] = to_u8(buf[i * ch + 1]);
                out[o + 2] = to_u8(buf[i * ch + 2]);
                out[o + 3] = to_u8(buf[i * ch + 3]);
            }
        }
        _ => return Err("JXL 通道数无效".to_owned()),
    }

    let img = RgbaImage::from_raw(w, h, out).ok_or_else(|| "构造 JXL RGBA 图像失败".to_owned())?;
    Ok(DynamicImage::ImageRgba8(img))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_invalid_jxl_returns_err() {
        let path = std::env::temp_dir().join("rupic_unit_test_invalid.jxl");
        std::fs::write(&path, b"not a valid jxl file").expect("write invalid jxl");
        assert!(read_jxl_dimensions(&path).is_err());
        assert!(decode_jxl(&path).is_err());
        let _ = std::fs::remove_file(path);
    }
}
