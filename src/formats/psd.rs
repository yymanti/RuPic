//! 纯 Rust Photoshop PSD/PSB 快速合并图层预览解码器
//! 支持 Gray/GrayA、RGB/RGBA、CMYK 色彩模式，8-bit / 16-bit 位深，Raw 与 PackBits RLE 压缩。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use image::{DynamicImage, RgbaImage};

#[derive(Debug, Clone, Copy)]
struct PsdHeader {
    version: u16,
    channels: u16,
    height: u32,
    width: u32,
    depth: u16,
    color_mode: u16,
}

fn read_u16_be(r: &mut impl Read) -> Result<u16, String> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b).map_err(|e| format!("读取 PSD 失败: {e}"))?;
    Ok(u16::from_be_bytes(b))
}

fn read_u32_be(r: &mut impl Read) -> Result<u32, String> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b).map_err(|e| format!("读取 PSD 失败: {e}"))?;
    Ok(u32::from_be_bytes(b))
}

fn read_u64_be(r: &mut impl Read) -> Result<u64, String> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b).map_err(|e| format!("读取 PSD 失败: {e}"))?;
    Ok(u64::from_be_bytes(b))
}

fn parse_header(r: &mut impl Read) -> Result<PsdHeader, String> {
    let mut sig = [0u8; 4];
    r.read_exact(&mut sig).map_err(|e| format!("读取 PSD 头失败: {e}"))?;
    if &sig != b"8BPS" {
        return Err("不是有效的 PSD/PSB 文件".to_owned());
    }
    let version = read_u16_be(r)?;
    if version != 1 && version != 2 {
        return Err(format!("不支持的 PSD 版本: {version}"));
    }
    let mut reserved = [0u8; 6];
    r.read_exact(&mut reserved).map_err(|e| format!("读取 PSD 保留字段失败: {e}"))?;
    let channels = read_u16_be(r)?;
    let height = read_u32_be(r)?;
    let width = read_u32_be(r)?;
    let depth = read_u16_be(r)?;
    let color_mode = read_u16_be(r)?;

    if width == 0 || height == 0 || channels == 0 {
        return Err("PSD 尺寸或通道数无效".to_owned());
    }
    Ok(PsdHeader {
        version,
        channels,
        height,
        width,
        depth,
        color_mode,
    })
}

/// 仅读取 PSD/PSB 前 26 字节头获取宽高
pub fn read_psd_dimensions(path: &Path) -> Result<(u32, u32), String> {
    let mut file = File::open(path).map_err(|e| format!("无法打开 PSD 文件: {e}"))?;
    let hdr = parse_header(&mut file)?;
    Ok((hdr.width, hdr.height))
}

fn decode_packbits_row(src: &[u8], expected_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(expected_len);
    let mut i = 0;
    while i < src.len() && out.len() < expected_len {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let count = (n as usize) + 1;
            let end = (i + count).min(src.len());
            let take = end.saturating_sub(i).min(expected_len - out.len());
            out.extend_from_slice(&src[i..i + take]);
            i += count;
        } else if n > -128 {
            let count = (1 - n as isize) as usize;
            if i < src.len() {
                let val = src[i];
                let take = count.min(expected_len - out.len());
                out.resize(out.len() + take, val);
                i += 1;
            } else {
                break;
            }
        }
        // n == -128 is noop
    }
    if out.len() < expected_len {
        out.resize(expected_len, 0);
    }
    out
}

/// 解码 PSD/PSB 合并图层预览图
pub fn decode_psd(path: &Path) -> Result<DynamicImage, String> {
    let mut file = File::open(path).map_err(|e| format!("无法打开 PSD 文件: {e}"))?;
    let hdr = parse_header(&mut file)?;

    if hdr.depth != 8 && hdr.depth != 16 {
        return Err(format!("暂不支持的 PSD 位深: {}-bit", hdr.depth));
    }

    // 跳过 Color Mode Data
    let color_mode_len = read_u32_be(&mut file)? as i64;
    file.seek(SeekFrom::Current(color_mode_len))
        .map_err(|e| format!("跳过 PSD Color Mode Data 失败: {e}"))?;

    // 跳过 Image Resources
    let resources_len = read_u32_be(&mut file)? as i64;
    file.seek(SeekFrom::Current(resources_len))
        .map_err(|e| format!("跳过 PSD Image Resources 失败: {e}"))?;

    // 跳过 Layer and Mask Info
    let layer_mask_len = if hdr.version == 2 {
        read_u64_be(&mut file)? as i64
    } else {
        read_u32_be(&mut file)? as i64
    };
    file.seek(SeekFrom::Current(layer_mask_len))
        .map_err(|e| format!("跳过 PSD Layer Info 失败: {e}"))?;

    // Section 5: Merged Image Data
    let compression = read_u16_be(&mut file)?;
    let bytes_per_sample = (hdr.depth / 8) as usize;
    let row_bytes = (hdr.width as usize)
        .checked_mul(bytes_per_sample)
        .ok_or_else(|| "PSD 行宽溢出".to_owned())?;
    let plane_bytes = row_bytes
        .checked_mul(hdr.height as usize)
        .ok_or_else(|| "PSD 通道大小溢出".to_owned())?;
    let ch_count = hdr.channels as usize;

    let mut planes: Vec<Vec<u8>> = Vec::with_capacity(ch_count);
    match compression {
        0 => {
            // Raw
            for _ in 0..ch_count {
                let mut buf = vec![0u8; plane_bytes];
                file.read_exact(&mut buf)
                    .map_err(|e| format!("读取 PSD Raw 像素失败: {e}"))?;
                planes.push(buf);
            }
        }
        1 => {
            // RLE (PackBits)
            let scanline_count = (hdr.height as usize) * ch_count;
            let mut row_lens = Vec::with_capacity(scanline_count);
            for _ in 0..scanline_count {
                let len = if hdr.version == 2 {
                    read_u32_be(&mut file)? as usize
                } else {
                    read_u16_be(&mut file)? as usize
                };
                row_lens.push(len);
            }
            for c in 0..ch_count {
                let mut plane = Vec::with_capacity(plane_bytes);
                for y in 0..hdr.height as usize {
                    let rlen = row_lens[c * hdr.height as usize + y];
                    let mut packed = vec![0u8; rlen];
                    file.read_exact(&mut packed)
                        .map_err(|e| format!("读取 PSD RLE 行失败: {e}"))?;
                    let row = decode_packbits_row(&packed, row_bytes);
                    plane.extend_from_slice(&row);
                }
                planes.push(plane);
            }
        }
        _ => {
            return Err(format!("暂不支持的 PSD 压缩方式: {compression}"));
        }
    }

    let sample_at = |plane: &[u8], idx: usize| -> u8 {
        if bytes_per_sample == 2 {
            // 16-bit big-endian -> 高 8 位
            plane[idx * 2]
        } else {
            plane[idx]
        }
    };

    let pixel_count = (hdr.width as usize) * (hdr.height as usize);
    let mut out = vec![255u8; pixel_count * 4];

    match hdr.color_mode {
        // Grayscale
        1 => {
            let g_plane = &planes[0];
            let a_plane = if planes.len() >= 2 { Some(&planes[1]) } else { None };
            for i in 0..pixel_count {
                let g = sample_at(g_plane, i);
                let a = a_plane.map(|p| sample_at(p, i)).unwrap_or(255);
                let o = i * 4;
                out[o] = g;
                out[o + 1] = g;
                out[o + 2] = g;
                out[o + 3] = a;
            }
        }
        // RGB
        3 => {
            if planes.len() < 3 {
                return Err("PSD RGB 通道不足".to_owned());
            }
            let r_plane = &planes[0];
            let g_plane = &planes[1];
            let b_plane = &planes[2];
            let a_plane = if planes.len() >= 4 { Some(&planes[3]) } else { None };
            for i in 0..pixel_count {
                let o = i * 4;
                out[o] = sample_at(r_plane, i);
                out[o + 1] = sample_at(g_plane, i);
                out[o + 2] = sample_at(b_plane, i);
                out[o + 3] = a_plane.map(|p| sample_at(p, i)).unwrap_or(255);
            }
        }
        // CMYK（PSD 中 CMYK 值为反向：255 表示 0% 墨量，0 表示 100% 墨量）
        4 => {
            if planes.len() < 4 {
                return Err("PSD CMYK 通道不足".to_owned());
            }
            let a_plane = if planes.len() >= 5 { Some(&planes[4]) } else { None };
            for i in 0..pixel_count {
                let c = sample_at(&planes[0], i) as f32 / 255.0;
                let m = sample_at(&planes[1], i) as f32 / 255.0;
                let y = sample_at(&planes[2], i) as f32 / 255.0;
                let k = sample_at(&planes[3], i) as f32 / 255.0;
                let o = i * 4;
                out[o] = (c * k * 255.0).clamp(0.0, 255.0) as u8;
                out[o + 1] = (m * k * 255.0).clamp(0.0, 255.0) as u8;
                out[o + 2] = (y * k * 255.0).clamp(0.0, 255.0) as u8;
                out[o + 3] = a_plane.map(|p| sample_at(p, i)).unwrap_or(255);
            }
        }
        mode => {
            return Err(format!("暂不支持的 PSD 色彩模式: {mode}"));
        }
    }

    let img = RgbaImage::from_raw(hdr.width, hdr.height, out)
        .ok_or_else(|| "构造 PSD RGBA 图像失败".to_owned())?;
    Ok(DynamicImage::ImageRgba8(img))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_psd_minimal_raw_rgb() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"8BPS");
        bytes.extend_from_slice(&1u16.to_be_bytes()); // version 1
        bytes.extend_from_slice(&[0u8; 6]); // reserved
        bytes.extend_from_slice(&3u16.to_be_bytes()); // channels = 3
        bytes.extend_from_slice(&2u32.to_be_bytes()); // height = 2
        bytes.extend_from_slice(&2u32.to_be_bytes()); // width = 2
        bytes.extend_from_slice(&8u16.to_be_bytes()); // depth = 8
        bytes.extend_from_slice(&3u16.to_be_bytes()); // color_mode = RGB
        bytes.extend_from_slice(&0u32.to_be_bytes()); // color mode data len
        bytes.extend_from_slice(&0u32.to_be_bytes()); // image resources len
        bytes.extend_from_slice(&0u32.to_be_bytes()); // layer & mask len
        bytes.extend_from_slice(&0u16.to_be_bytes()); // compression = raw
        // R, G, B planes (4 pixels each)
        bytes.extend_from_slice(&[255, 0, 0, 255]); // R
        bytes.extend_from_slice(&[0, 255, 0, 255]); // G
        bytes.extend_from_slice(&[0, 0, 255, 255]); // B

        let mut path = std::env::temp_dir();
        path.push("rupic_unit_test_sample.psd");
        std::fs::write(&path, &bytes).expect("write temp psd");

        let dims = read_psd_dimensions(&path).expect("read_psd_dimensions");
        assert_eq!(dims, (2, 2));

        let img = decode_psd(&path).expect("decode_psd").to_rgba8();
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(1, 0).0, [0, 255, 0, 255]);
        assert_eq!(img.get_pixel(0, 1).0, [0, 0, 255, 255]);
        assert_eq!(img.get_pixel(1, 1).0, [255, 255, 255, 255]);

        let _ = std::fs::remove_file(path);
    }
}
