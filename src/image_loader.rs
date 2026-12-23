use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use exif::{In, Tag};
use image::imageops::FilterType;
use image::{DynamicImage, ImageReader, RgbaImage};
use tiff::decoder::{Decoder as TiffDecoder, DecodingResult, Limits as TiffLimits};
use tiff::tags::Tag as TiffTag;
use tiff::ColorType as TiffColorType;

#[derive(Debug, Clone, Default)]
pub struct ExifSummary {
    pub date_taken: Option<String>,
    pub camera: Option<String>,
    pub exposure: Option<String>,
    pub aperture: Option<String>,
    pub iso: Option<String>,
    pub focal_length: Option<String>,
    pub orientation: u32,
}

pub const MAX_SAFE_TEXTURE_EDGE: u32 = 8192;
pub const MAX_SAFE_TEXTURE_PIXELS: u64 = 32_000_000;
pub const MAX_ORIG_RETAIN_PIXELS: u64 = 250_000_000;

/// 计算安全的显示尺寸上限（同时受最大边长与总像素数限制，避免超出 GPU 纹理与 staging buffer 限制）
pub fn compute_safe_display_edge(
    width: u32,
    height: u32,
    max_edge: u32,
    max_pixels: u64,
) -> Option<u32> {
    if width == 0 || height == 0 || max_edge == 0 {
        return None;
    }
    let pixels = (width as u64).saturating_mul(height as u64);
    let max_dim = width.max(height);
    let edge_from_pixels = if pixels > max_pixels && max_pixels > 0 {
        let scale = (max_pixels as f64 / pixels as f64).sqrt();
        ((max_dim as f64) * scale).floor().max(1.0) as u32
    } else {
        max_dim
    };
    let target = max_edge.min(edge_from_pixels);
    if max_dim > target {
        Some(target)
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub orig_width: u32,
    pub orig_height: u32,
    pub rgba: Vec<u8>,
    /// 超大图降采样前的原始 RGBA8 像素（仅在总像素 ≤ MAX_ORIG_RETAIN_PIXELS 时保留，供局部 1:1 放大查看）
    pub orig_rgba: Option<Vec<u8>>,
    /// 动图（GIF/WebP）多帧序列：(RGBA8 像素, 帧延迟 ms)；静态图为空
    pub frames: Vec<(Vec<u8>, u32)>,
    pub page_count: usize,
    pub current_page: usize,
    pub format_name: String,
    pub file_size: u64,
    pub modified_display: Option<String>,
    pub exif: ExifSummary,
    pub icc_profile: Option<String>,
}

impl DecodedImage {
    /// 从原始像素缓冲区按归一化区域 [u0, v0, u1, v1] 裁切 1:1 局部细节，输出尺寸不超过 max_out_edge
    pub fn crop_orig_region(
        &self,
        norm_rect: [f32; 4],
        max_out_edge: u32,
    ) -> Option<(u32, u32, Vec<u8>, [f32; 4])> {
        let orig = self.orig_rgba.as_ref()?;
        let ow = self.orig_width;
        let oh = self.orig_height;
        if ow == 0 || oh == 0 || max_out_edge == 0 {
            return None;
        }
        let u0 = norm_rect[0].clamp(0.0, 1.0);
        let v0 = norm_rect[1].clamp(0.0, 1.0);
        let u1 = norm_rect[2].clamp(u0, 1.0);
        let v1 = norm_rect[3].clamp(v0, 1.0);
        let x0 = (u0 * ow as f32).floor() as u32;
        let y0 = (v0 * oh as f32).floor() as u32;
        let x1 = ((u1 * ow as f32).ceil() as u32).clamp(x0.saturating_add(1), ow);
        let y1 = ((v1 * oh as f32).ceil() as u32).clamp(y0.saturating_add(1), oh);
        let cw = x1 - x0;
        let ch = y1 - y0;
        if cw == 0 || ch == 0 {
            return None;
        }
        let src_stride = (ow as usize).saturating_mul(4);
        let row_bytes = (cw as usize).saturating_mul(4);
        let mut out = Vec::with_capacity(row_bytes.saturating_mul(ch as usize));
        for y in y0..y1 {
            let start = (y as usize)
                .saturating_mul(src_stride)
                .saturating_add((x0 as usize).saturating_mul(4));
            let end = start.saturating_add(row_bytes);
            if end > orig.len() {
                return None;
            }
            out.extend_from_slice(&orig[start..end]);
        }
        let (final_w, final_h, final_rgba) = if cw.max(ch) > max_out_edge {
            downscale_rgba_fast(cw, ch, &out, max_out_edge)
        } else {
            (cw, ch, out)
        };
        let actual_norm = [
            x0 as f32 / ow as f32,
            y0 as f32 / oh as f32,
            x1 as f32 / ow as f32,
            y1 as f32 / oh as f32,
        ];
        Some((final_w, final_h, final_rgba, actual_norm))
    }
}

fn format_system_time(time: std::time::SystemTime) -> Option<String> {
    let secs = time.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    // 粗略按本地 +08:00 偏移或 UTC 展示 YYYY/MM/DD HH:MM（避免引入 chrono 依赖）
    let local_secs = secs + 8 * 3600;
    let days = (local_secs / 86_400) as i64;
    let rem = local_secs % 86_400;
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;

    // Howard Hinnant civil_from_days 算法
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    Some(format!("{year:04}/{m:02}/{d:02} {hour:02}:{minute:02}"))
}

/// 快速两级降采样：当原图远大于目标尺寸时先做整数步长采样，再执行 Triangle 插值，
/// 对 4K/8K 大图缩略图生成提速 10–20 倍
pub fn downscale_rgba_fast(width: u32, height: u32, rgba: &[u8], max_edge: u32) -> (u32, u32, Vec<u8>) {
    let max_dim = width.max(height);
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if max_dim <= max_edge || width == 0 || height == 0 || max_edge == 0 || rgba.len() < expected {
        return (width, height, rgba.to_vec());
    }

    let step = (max_dim / max_edge.saturating_mul(2).max(1)).max(1) as usize;
    let (sw, sh, buf) = if step > 1 {
        let nw = (width as usize).div_ceil(step) as u32;
        let nh = (height as usize).div_ceil(step) as u32;
        let mut sub = Vec::with_capacity(
            (nw as usize)
                .saturating_mul(nh as usize)
                .saturating_mul(4),
        );
        let row_stride = width as usize * 4;
        for y in 0..nh as usize {
            let sy = (y * step).min(height as usize - 1);
            let row_off = sy * row_stride;
            for x in 0..nw as usize {
                let sx = (x * step).min(width as usize - 1);
                let off = row_off + sx * 4;
                sub.extend_from_slice(&rgba[off..off + 4]);
            }
        }
        (nw, nh, sub)
    } else {
        (width, height, rgba.to_vec())
    };

    let scale = max_edge as f32 / sw.max(sh) as f32;
    let tw = ((sw as f32 * scale).round() as u32).max(1);
    let th = ((sh as f32 * scale).round() as u32).max(1);

    let Some(img) = RgbaImage::from_raw(sw, sh, buf) else {
        return (width, height, rgba.to_vec());
    };
    let resized = image::imageops::resize(&img, tw, th, FilterType::Triangle);
    let (rw, rh) = resized.dimensions();
    (rw, rh, resized.into_raw())
}

fn read_exif(path: &Path) -> ExifSummary {
    let mut summary = ExifSummary {
        orientation: 1,
        ..Default::default()
    };

    let Ok(file) = File::open(path) else {
        return summary;
    };
    let mut bufreader = BufReader::new(file);
    let Ok(exif) = exif::Reader::new().read_from_container(&mut bufreader) else {
        return summary;
    };

    if let Some(f) = exif.get_field(Tag::Orientation, In::PRIMARY) {
        if let Some(v) = f.value.get_uint(0) {
            summary.orientation = v;
        }
    }
    if let Some(f) = exif.get_field(Tag::DateTimeOriginal, In::PRIMARY) {
        summary.date_taken = Some(f.display_value().to_string());
    }
    let make = exif
        .get_field(Tag::Make, In::PRIMARY)
        .map(|f| f.display_value().to_string().trim().to_owned());
    let model = exif
        .get_field(Tag::Model, In::PRIMARY)
        .map(|f| f.display_value().to_string().trim().to_owned());
    summary.camera = match (make, model) {
        (Some(mk), Some(md)) if !md.is_empty() => {
            if md.to_lowercase().starts_with(&mk.to_lowercase()) {
                Some(md)
            } else {
                Some(format!("{mk} {md}"))
            }
        }
        (None, Some(md)) if !md.is_empty() => Some(md),
        (Some(mk), None) if !mk.is_empty() => Some(mk),
        _ => None,
    };
    if let Some(f) = exif.get_field(Tag::ExposureTime, In::PRIMARY) {
        summary.exposure = Some(f.display_value().with_unit(&exif).to_string());
    }
    if let Some(f) = exif.get_field(Tag::FNumber, In::PRIMARY) {
        summary.aperture = Some(f.display_value().with_unit(&exif).to_string());
    }
    if let Some(f) = exif.get_field(Tag::PhotographicSensitivity, In::PRIMARY) {
        summary.iso = Some(f.display_value().to_string());
    }
    if let Some(f) = exif.get_field(Tag::FocalLength, In::PRIMARY) {
        summary.focal_length = Some(f.display_value().with_unit(&exif).to_string());
    }

    summary
}

fn apply_orientation(img: DynamicImage, orientation: u32) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

fn file_ext_lower(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}

fn is_tiff_ext(path: &Path) -> bool {
    matches!(file_ext_lower(path).as_str(), "tif" | "tiff")
}

fn is_svg_ext(ext: &str) -> bool {
    matches!(ext, "svg" | "svgz")
}

fn is_psd_ext(ext: &str) -> bool {
    ext == "psd"
}

fn is_jxl_ext(ext: &str) -> bool {
    ext == "jxl"
}

fn is_wic_ext(ext: &str) -> bool {
    matches!(
        ext,
        "heic" | "heif" | "hif" | "avif" | "jxr" | "wdp" | "hdp"
    )
}

/// 将 CIE L*a*b*（0..=1）近似转换为 sRGB
fn lab_to_rgb(l_norm: f32, a_norm: f32, b_norm: f32) -> (u8, u8, u8) {
    let l = l_norm * 100.0;
    let a = a_norm * 255.0 - 128.0;
    let b = b_norm * 255.0 - 128.0;

    let fy = (l + 16.0) / 116.0;
    let fx = a / 500.0 + fy;
    let fz = fy - b / 200.0;

    let f_inv = |t: f32| -> f32 {
        let t3 = t * t * t;
        if t3 > 0.008_856 {
            t3
        } else {
            (t - 16.0 / 116.0) / 7.787
        }
    };

    // D65 reference white
    let x = 0.950_47 * f_inv(fx);
    let y = 1.000_00 * f_inv(fy);
    let z = 1.088_83 * f_inv(fz);

    let r_lin = 3.2406 * x - 1.5372 * y - 0.4986 * z;
    let g_lin = -0.9689 * x + 1.8758 * y + 0.0415 * z;
    let b_lin = 0.0557 * x - 0.2040 * y + 1.0570 * z;

    let gamma = |c: f32| -> u8 {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.003_130_8 {
            12.92 * c
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round().clamp(0.0, 255.0) as u8
    };

    (gamma(r_lin), gamma(g_lin), gamma(b_lin))
}

/// 将任意归一化样本 [0.0..=1.0] 按 TiffColorType 转为 RGBA8
fn normalized_samples_to_rgba8(
    samples: &[f32],
    color_type: TiffColorType,
    width: u32,
    height: u32,
    palette: Option<&[u16]>,
) -> Option<RgbaImage> {
    let pixel_count = (width as usize).checked_mul(height as usize)?;
    let mut out = vec![255u8; pixel_count.checked_mul(4)?];
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;

    match color_type {
        TiffColorType::Gray(_) => {
            if samples.len() < pixel_count {
                return None;
            }
            for i in 0..pixel_count {
                let g = to_u8(samples[i]);
                let o = i * 4;
                out[o] = g;
                out[o + 1] = g;
                out[o + 2] = g;
                out[o + 3] = 255;
            }
        }
        TiffColorType::GrayA(_) => {
            if samples.len() < pixel_count * 2 {
                return None;
            }
            for i in 0..pixel_count {
                let g = to_u8(samples[i * 2]);
                let a = to_u8(samples[i * 2 + 1]);
                let o = i * 4;
                out[o] = g;
                out[o + 1] = g;
                out[o + 2] = g;
                out[o + 3] = a;
            }
        }
        TiffColorType::RGB(_) => {
            if samples.len() < pixel_count * 3 {
                return None;
            }
            for i in 0..pixel_count {
                let o = i * 4;
                out[o] = to_u8(samples[i * 3]);
                out[o + 1] = to_u8(samples[i * 3 + 1]);
                out[o + 2] = to_u8(samples[i * 3 + 2]);
                out[o + 3] = 255;
            }
        }
        TiffColorType::RGBA(_) => {
            if samples.len() < pixel_count * 4 {
                return None;
            }
            for i in 0..pixel_count {
                let o = i * 4;
                out[o] = to_u8(samples[i * 4]);
                out[o + 1] = to_u8(samples[i * 4 + 1]);
                out[o + 2] = to_u8(samples[i * 4 + 2]);
                out[o + 3] = to_u8(samples[i * 4 + 3]);
            }
        }
        TiffColorType::CMYK(_) => {
            if samples.len() < pixel_count * 4 {
                return None;
            }
            for i in 0..pixel_count {
                let c = samples[i * 4].clamp(0.0, 1.0);
                let m = samples[i * 4 + 1].clamp(0.0, 1.0);
                let y = samples[i * 4 + 2].clamp(0.0, 1.0);
                let k = samples[i * 4 + 3].clamp(0.0, 1.0);
                let o = i * 4;
                out[o] = ((1.0 - c) * (1.0 - k) * 255.0).clamp(0.0, 255.0) as u8;
                out[o + 1] = ((1.0 - m) * (1.0 - k) * 255.0).clamp(0.0, 255.0) as u8;
                out[o + 2] = ((1.0 - y) * (1.0 - k) * 255.0).clamp(0.0, 255.0) as u8;
                out[o + 3] = 255;
            }
        }
        TiffColorType::CMYKA(_) => {
            if samples.len() < pixel_count * 5 {
                return None;
            }
            for i in 0..pixel_count {
                let c = samples[i * 5].clamp(0.0, 1.0);
                let m = samples[i * 5 + 1].clamp(0.0, 1.0);
                let y = samples[i * 5 + 2].clamp(0.0, 1.0);
                let k = samples[i * 5 + 3].clamp(0.0, 1.0);
                let a = to_u8(samples[i * 5 + 4]);
                let o = i * 4;
                out[o] = ((1.0 - c) * (1.0 - k) * 255.0).clamp(0.0, 255.0) as u8;
                out[o + 1] = ((1.0 - m) * (1.0 - k) * 255.0).clamp(0.0, 255.0) as u8;
                out[o + 2] = ((1.0 - y) * (1.0 - k) * 255.0).clamp(0.0, 255.0) as u8;
                out[o + 3] = a;
            }
        }
        TiffColorType::YCbCr(_) => {
            if samples.len() < pixel_count * 3 {
                return None;
            }
            for i in 0..pixel_count {
                let y = samples[i * 3].clamp(0.0, 1.0) * 255.0;
                let cb = samples[i * 3 + 1].clamp(0.0, 1.0) * 255.0 - 128.0;
                let cr = samples[i * 3 + 2].clamp(0.0, 1.0) * 255.0 - 128.0;
                let o = i * 4;
                out[o] = (y + 1.402 * cr).clamp(0.0, 255.0) as u8;
                out[o + 1] = (y - 0.344_136 * cb - 0.714_136 * cr).clamp(0.0, 255.0) as u8;
                out[o + 2] = (y + 1.772 * cb).clamp(0.0, 255.0) as u8;
                out[o + 3] = 255;
            }
        }
        TiffColorType::Lab(_) => {
            if samples.len() < pixel_count * 3 {
                return None;
            }
            for i in 0..pixel_count {
                let (r, g, b) = lab_to_rgb(samples[i * 3], samples[i * 3 + 1], samples[i * 3 + 2]);
                let o = i * 4;
                out[o] = r;
                out[o + 1] = g;
                out[o + 2] = b;
                out[o + 3] = 255;
            }
        }
        TiffColorType::Palette(_) => {
            let cmap = palette?;
            let entries = cmap.len() / 3;
            if entries == 0 || samples.len() < pixel_count {
                return None;
            }
            for i in 0..pixel_count {
                let idx = (samples[i].round().max(0.0) as usize).min(entries - 1);
                let o = i * 4;
                out[o] = (cmap[idx] >> 8) as u8;
                out[o + 1] = (cmap[entries + idx] >> 8) as u8;
                out[o + 2] = (cmap[entries * 2 + idx] >> 8) as u8;
                out[o + 3] = 255;
            }
        }
        TiffColorType::Multiband { num_samples, .. } => {
            let n = num_samples as usize;
            if n == 0 || samples.len() < pixel_count * n {
                return None;
            }
            for i in 0..pixel_count {
                let base = i * n;
                let o = i * 4;
                if n >= 4 {
                    out[o] = to_u8(samples[base]);
                    out[o + 1] = to_u8(samples[base + 1]);
                    out[o + 2] = to_u8(samples[base + 2]);
                    out[o + 3] = to_u8(samples[base + 3]);
                } else if n == 3 {
                    out[o] = to_u8(samples[base]);
                    out[o + 1] = to_u8(samples[base + 1]);
                    out[o + 2] = to_u8(samples[base + 2]);
                    out[o + 3] = 255;
                } else if n == 2 {
                    let g = to_u8(samples[base]);
                    out[o] = g;
                    out[o + 1] = g;
                    out[o + 2] = g;
                    out[o + 3] = to_u8(samples[base + 1]);
                } else {
                    let g = to_u8(samples[base]);
                    out[o] = g;
                    out[o + 1] = g;
                    out[o + 2] = g;
                    out[o + 3] = 255;
                }
            }
        }
        _ => return None,
    }

    RgbaImage::from_raw(width, height, out)
}

fn decoding_result_to_normalized(result: DecodingResult, color_type: TiffColorType) -> Vec<f32> {
    let bit_depth = color_type.bit_depth();
    let is_palette = matches!(color_type, TiffColorType::Palette(_));

    match result {
        DecodingResult::U8(v) => {
            if is_palette {
                return v.into_iter().map(|x| x as f32).collect();
            }
            let max_val = if bit_depth > 0 && bit_depth < 8 {
                ((1u32 << bit_depth) - 1) as f32
            } else {
                255.0
            };
            let max_sample = v.iter().copied().max().unwrap_or(0) as f32;
            let denom = if bit_depth > 0 && bit_depth < 8 && max_sample > max_val {
                255.0
            } else {
                max_val.max(1.0)
            };
            v.into_iter().map(|x| x as f32 / denom).collect()
        }
        DecodingResult::U16(v) => {
            if is_palette {
                return v.into_iter().map(|x| x as f32).collect();
            }
            let denom = if bit_depth > 0 && bit_depth < 16 {
                ((1u32 << bit_depth) - 1) as f32
            } else {
                let max_sample = v.iter().copied().max().unwrap_or(0);
                // 常见 10/12-bit 显微/科学/医疗 TIFF 常存储在 16-bit 容器中，避免画面发黑
                if max_sample > 0 && max_sample <= 4095 {
                    max_sample as f32
                } else {
                    65535.0
                }
            };
            v.into_iter().map(|x| x as f32 / denom.max(1.0)).collect()
        }
        DecodingResult::U32(v) => {
            let (min, max) = v
                .iter()
                .fold((u32::MAX, 0u32), |(lo, hi), &x| (lo.min(x), hi.max(x)));
            let span = (max.saturating_sub(min)) as f64;
            if span <= 0.0 {
                vec![if max > 0 { 0.5 } else { 0.0 }; v.len()]
            } else {
                v.into_iter()
                    .map(|x| ((x - min) as f64 / span) as f32)
                    .collect()
            }
        }
        DecodingResult::U64(v) => {
            let (min, max) = v
                .iter()
                .fold((u64::MAX, 0u64), |(lo, hi), &x| (lo.min(x), hi.max(x)));
            let span = (max.saturating_sub(min)) as f64;
            if span <= 0.0 {
                vec![if max > 0 { 0.5 } else { 0.0 }; v.len()]
            } else {
                v.into_iter()
                    .map(|x| ((x - min) as f64 / span) as f32)
                    .collect()
            }
        }
        DecodingResult::I8(v) => {
            let (min, max) = v
                .iter()
                .fold((i8::MAX, i8::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
            let span = (max as f32) - (min as f32);
            if span <= 0.0 {
                vec![0.5; v.len()]
            } else {
                v.into_iter().map(|x| (x as f32 - min as f32) / span).collect()
            }
        }
        DecodingResult::I16(v) => {
            let (min, max) = v
                .iter()
                .fold((i16::MAX, i16::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
            let span = (max as f32) - (min as f32);
            if span <= 0.0 {
                vec![0.5; v.len()]
            } else {
                v.into_iter().map(|x| (x as f32 - min as f32) / span).collect()
            }
        }
        DecodingResult::I32(v) => {
            let (min, max) = v
                .iter()
                .fold((i32::MAX, i32::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
            let span = (max as f64) - (min as f64);
            if span <= 0.0 {
                vec![0.5; v.len()]
            } else {
                v.into_iter()
                    .map(|x| ((x as f64 - min as f64) / span) as f32)
                    .collect()
            }
        }
        DecodingResult::I64(v) => {
            let (min, max) = v
                .iter()
                .fold((i64::MAX, i64::MIN), |(lo, hi), &x| (lo.min(x), hi.max(x)));
            let span = (max as f64) - (min as f64);
            if span <= 0.0 {
                vec![0.5; v.len()]
            } else {
                v.into_iter()
                    .map(|x| ((x as f64 - min as f64) / span) as f32)
                    .collect()
            }
        }
        DecodingResult::F16(v) => {
            let floats: Vec<f32> = v.into_iter().map(|x| x.to_f32()).collect();
            normalize_f32_samples(floats)
        }
        DecodingResult::F32(v) => normalize_f32_samples(v),
        DecodingResult::F64(v) => {
            let floats: Vec<f32> = v.into_iter().map(|x| x as f32).collect();
            normalize_f32_samples(floats)
        }
    }
}

fn normalize_f32_samples(v: Vec<f32>) -> Vec<f32> {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for &x in &v {
        if x.is_finite() {
            if x < min {
                min = x;
            }
            if x > max {
                max = x;
            }
        }
    }
    if !min.is_finite() || !max.is_finite() {
        return vec![0.0; v.len()];
    }
    if min >= 0.0 && max <= 1.0 {
        return v
            .into_iter()
            .map(|x| if x.is_finite() { x } else { 0.0 })
            .collect();
    }
    let span = max - min;
    if span <= 1e-12 {
        return vec![0.5; v.len()];
    }
    v.into_iter()
        .map(|x| {
            if x.is_finite() {
                (x - min) / span
            } else {
                0.0
            }
        })
        .collect()
}

fn try_decode_tiff_inner(
    path: &Path,
    requested_page: usize,
) -> Result<(DynamicImage, usize, usize, Option<Vec<u8>>), String> {
    let file = File::open(path).map_err(|e| format!("无法打开 TIFF 文件: {e}"))?;
    let mut decoder = TiffDecoder::new(BufReader::new(file))
        .map_err(|e| format!("TIFF 解析失败: {e}"))?
        .with_limits(TiffLimits::unlimited());

    // 统计总页数
    let mut page_count = 1usize;
    while decoder.more_images() {
        if decoder.next_image().is_err() {
            break;
        }
        page_count += 1;
    }

    let target_page = requested_page.min(page_count.saturating_sub(1));
    decoder
        .seek_to_image(target_page)
        .map_err(|e| format!("无法跳转到 TIFF 第 {} 页: {e}", target_page + 1))?;

    let (w, h) = decoder
        .dimensions()
        .map_err(|e| format!("读取 TIFF 尺寸失败: {e}"))?;
    let color_type = decoder
        .colortype()
        .map_err(|e| format!("读取 TIFF 色彩格式失败: {e}"))?;

    let palette = if matches!(color_type, TiffColorType::Palette(_)) {
        decoder.get_tag_u16_vec(TiffTag::ColorMap).ok()
    } else {
        None
    };

    let icc_bytes = decoder.get_tag_u8_vec(TiffTag::Unknown(34675)).ok();

    let result = decoder
        .read_image()
        .map_err(|e| format!("解码 TIFF 像素失败: {e}"))?;

    let normalized = decoding_result_to_normalized(result, color_type);
    let rgba = normalized_samples_to_rgba8(&normalized, color_type, w, h, palette.as_deref())
        .ok_or_else(|| format!("不支持的 TIFF 色彩类型: {color_type:?}"))?;

    Ok((DynamicImage::ImageRgba8(rgba), page_count, target_page, icc_bytes))
}

fn load_tiff(
    path: &Path,
    requested_page: usize,
) -> Result<(DynamicImage, usize, usize, Option<Vec<u8>>), String> {
    if let Ok(ok) = try_decode_tiff_inner(path, requested_page) {
        return Ok(ok);
    }
    // 优先回退给 Windows WIC 原生 TIFF 解码器（覆盖 LZW/JPEG/Zip 等各类特殊子格式）
    if let Ok((w, h, rgba, count, cur)) = crate::win_wic::decode_image_wic(path, requested_page) {
        if let Some(img) = RgbaImage::from_raw(w, h, rgba) {
            return Ok((DynamicImage::ImageRgba8(img), count, cur, None));
        }
    }
    // 最后回退给 image crate
    let fallback = image::open(path).map_err(|e| format!("TIFF 解码失败: {e}"))?;
    Ok((fallback, 1, 0, None))
}

/// 统一快速读取图片头尺寸（支持 TIFF 无限制、SVG、PSD、WIC 格式与 RAW）
pub fn read_image_dimensions(path: &Path) -> Result<(u32, u32), String> {
    let ext = file_ext_lower(path);
    if is_tiff_ext(path) {
        if let Ok(file) = File::open(path) {
            if let Ok(dec) = TiffDecoder::new(BufReader::new(file)) {
                let mut dec = dec.with_limits(TiffLimits::unlimited());
                if let Ok(dims) = dec.dimensions() {
                    if dims.0 > 0 && dims.1 > 0 {
                        return Ok(dims);
                    }
                }
            }
        }
        return crate::win_wic::read_dimensions_wic(path);
    }
    if is_svg_ext(&ext) {
        return crate::formats::svg::read_svg_dimensions(path);
    }
    if is_psd_ext(&ext) {
        return crate::formats::psd::read_psd_dimensions(path);
    }
    if is_jxl_ext(&ext) {
        return crate::formats::jxl::read_jxl_dimensions(path);
    }
    if is_wic_ext(&ext) {
        return crate::win_wic::read_dimensions_wic(path);
    }
    if crate::formats::raw_preview::is_raw_ext(&ext) {
        return crate::formats::raw_preview::read_raw_dimensions(path);
    }
    match image::image_dimensions(path) {
        Ok(dims) if dims.0 > 0 && dims.1 > 0 => Ok(dims),
        Ok(_) => Err("图像尺寸为 0".to_owned()),
        Err(e) => crate::win_wic::read_dimensions_wic(path).map_err(|_| format!("读取尺寸失败: {e}")),
    }
}

/// 解析 EXIF `DateTimeOriginal` 为 Unix 时间戳（用于全盘扫描时间线排序）
pub fn parse_exif_taken_ts(path: &Path) -> Option<i64> {
    let file = File::open(path).ok()?;
    let mut bufreader = BufReader::new(file);
    let exif = exif::Reader::new().read_from_container(&mut bufreader).ok()?;
    let field = exif.get_field(Tag::DateTimeOriginal, In::PRIMARY)?;
    let s = field.display_value().to_string();
    // 典型格式: "2024-08-15 14:30:22" 或 "2024:08:15 14:30:22"
    let clean = s.trim().trim_matches('"').replace(':', "-");
    let mut parts = clean.split_whitespace();
    let date_part = parts.next()?;
    let time_part = parts.next().unwrap_or("00-00-00");
    let mut dp = date_part.split('-');
    let y: i64 = dp.next()?.parse().ok()?;
    let m: u32 = dp.next()?.parse().ok()?;
    let d: u32 = dp.next()?.parse().ok()?;
    let mut tp = time_part.split('-');
    let hh: i64 = tp.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let mm: i64 = tp.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let ss: i64 = tp.next().and_then(|v| v.parse().ok()).unwrap_or(0);

    // Howard Hinnant days_from_civil 算法
    let y_adj = y - if m <= 2 { 1 } else { 0 };
    let era = y_adj.div_euclid(400);
    let yoe = (y_adj - era * 400) as u64;
    let m_u = m as u64;
    let d_u = d as u64;
    let doy = (153 * (if m_u > 2 { m_u - 3 } else { m_u + 9 }) + 2) / 5 + d_u - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe as i64 - 719_468;
    // EXIF 通常为本地时间（按 +08:00 转回 UTC）
    Some(days * 86_400 + hh * 3600 + mm * 60 + ss - 8 * 3600)
}

fn load_animated_frames(path: &Path, ext: &str) -> Option<(u32, u32, Vec<(Vec<u8>, u32)>)> {
    use image::AnimationDecoder;
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);
    let frames_iter: Vec<image::Frame> = match ext {
        "gif" => {
            let dec = image::codecs::gif::GifDecoder::new(reader).ok()?;
            dec.into_frames().take(240).filter_map(Result::ok).collect()
        }
        "webp" => {
            let dec = image::codecs::webp::WebPDecoder::new(reader).ok()?;
            if !dec.has_animation() {
                return None;
            }
            dec.into_frames().take(240).filter_map(Result::ok).collect()
        }
        _ => return None,
    };
    if frames_iter.len() <= 1 {
        return None;
    }
    let (w, h) = frames_iter[0].buffer().dimensions();
    let frames: Vec<(Vec<u8>, u32)> = frames_iter
        .into_iter()
        .map(|f| {
            let (num, den) = f.delay().numer_denom_ms();
            let ms = if den == 0 { 100 } else { (num / den).max(20) };
            (f.into_buffer().into_raw(), ms)
        })
        .collect();
    Some((w, h, frames))
}

/// 加载完整图像（支持多页 TIFF、GIF/WebP 动图与 EXIF 自动方向纠正）
pub fn load_image(path: &Path, page: usize) -> Result<DecodedImage, String> {
    let meta = std::fs::metadata(path).ok();
    let file_size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let file_modified = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(format_system_time);
    let exif = read_exif(path);
    let modified_display = exif.date_taken.clone().or(file_modified);

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    // 动图 GIF / WebP 多帧解码
    if matches!(ext.as_str(), "gif" | "webp") {
        if let Some((w, h, frames)) = load_animated_frames(path, &ext) {
            let first = frames[0].0.clone();
            return Ok(DecodedImage {
                width: w,
                height: h,
                orig_width: w,
                orig_height: h,
                rgba: first,
                orig_rgba: None,
                frames,
                page_count: 1,
                current_page: 0,
                format_name: ext.to_uppercase(),
                file_size,
                modified_display,
                exif,
                icc_profile: None,
            });
        }
    }

    // SVG / SVGZ 矢量图渲染（默认最大边长 2048px）
    if is_svg_ext(&ext) {
        let (width, height, rgba) = crate::formats::svg::decode_svg(path, 2048)?;
        return Ok(DecodedImage {
            width,
            height,
            orig_width: width,
            orig_height: height,
            rgba,
            orig_rgba: None,
            frames: Vec::new(),
            page_count: 1,
            current_page: 0,
            format_name: ext.to_uppercase(),
            file_size,
            modified_display,
            exif,
            icc_profile: Some("sRGB (矢量渲染)".to_owned()),
        });
    }

    let (raw_img, page_count, current_page, format_name, icc_bytes) = if is_tiff_ext(path) {
        let (img, count, cur, icc) = load_tiff(path, page)?;
        (img, count, cur, "TIFF".to_owned(), icc)
    } else if is_psd_ext(&ext) {
        let img = crate::formats::psd::decode_psd(path)?;
        (img, 1, 0, "PSD".to_owned(), None)
    } else if is_jxl_ext(&ext) {
        let img = crate::formats::jxl::decode_jxl(path)?;
        (img, 1, 0, "JXL".to_owned(), None)
    } else if crate::formats::raw_preview::is_raw_ext(&ext) {
        let img = crate::formats::raw_preview::decode_raw_preview(path)?;
        (img, 1, 0, ext.to_uppercase(), None)
    } else if is_wic_ext(&ext) {
        let (w, h, rgba, count, cur) = crate::win_wic::decode_image_wic(path, page)?;
        let img = RgbaImage::from_raw(w, h, rgba)
            .ok_or_else(|| "构造 WIC 图像失败".to_owned())?;
        (DynamicImage::ImageRgba8(img), count, cur, ext.to_uppercase(), None)
    } else {
        let decoded = ImageReader::open(path)
            .map_err(|e| format!("无法打开文件: {e}"))
            .and_then(|r| {
                r.with_guessed_format()
                    .map_err(|e| format!("无法识别格式: {e}"))
            })
            .and_then(|r| {
                use image::ImageDecoder;
                let fmt = r
                    .format()
                    .map(|f| format!("{f:?}").to_uppercase())
                    .unwrap_or_else(|| ext.to_uppercase());
                let mut dec = r.into_decoder().map_err(|e| format!("解码器初始化失败: {e}"))?;
                let icc = dec.icc_profile().ok().flatten();
                let img = DynamicImage::from_decoder(dec)
                    .map_err(|e| format!("解码失败: {e}"))?;
                Ok((img, 1, 0, fmt, icc))
            });
        match decoded {
            Ok(ok) => ok,
            Err(orig_err) => {
                // 标准解码器失败时尝试 Windows WIC 兜底
                let (w, h, rgba, count, cur) = crate::win_wic::decode_image_wic(path, page)
                    .map_err(|_| orig_err)?;
                let img = RgbaImage::from_raw(w, h, rgba)
                    .ok_or_else(|| "构造 WIC 图像失败".to_owned())?;
                (DynamicImage::ImageRgba8(img), count, cur, ext.to_uppercase(), None)
            }
        }
    };

    let oriented = apply_orientation(raw_img, exif.orientation);
    let rgba = oriented.to_rgba8();
    let (orig_width, orig_height) = rgba.dimensions();
    let mut rgba_raw = rgba.into_raw();
    let icc_profile = if let Some(ref bytes) = icc_bytes {
        let desc = crate::color_mgmt::parse_icc_description(bytes);
        crate::color_mgmt::convert_rgba_icc_to_srgb(&mut rgba_raw, bytes);
        desc
    } else {
        None
    };

    let (width, height, rgba_raw, orig_rgba) = if let Some(safe_edge) = compute_safe_display_edge(
        orig_width,
        orig_height,
        MAX_SAFE_TEXTURE_EDGE,
        MAX_SAFE_TEXTURE_PIXELS,
    ) {
        let (dw, dh, scaled) = downscale_rgba_fast(orig_width, orig_height, &rgba_raw, safe_edge);
        let retain = (orig_width as u64).saturating_mul(orig_height as u64) <= MAX_ORIG_RETAIN_PIXELS;
        (dw, dh, scaled, if retain { Some(rgba_raw) } else { None })
    } else {
        (orig_width, orig_height, rgba_raw, None)
    };

    Ok(DecodedImage {
        width,
        height,
        orig_width,
        orig_height,
        rgba: rgba_raw,
        orig_rgba,
        frames: Vec::new(),
        page_count,
        current_page,
        format_name,
        file_size,
        modified_display,
        exif,
        icc_profile,
    })
}

/// 快速加载缩略图（两级快速降采样，用于缩略图通览栏）
pub fn load_thumbnail(path: &Path, max_edge: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let ext = file_ext_lower(path);
    if is_svg_ext(&ext) {
        return crate::formats::svg::decode_svg(path, max_edge);
    }
    let img = if is_tiff_ext(path) {
        load_tiff(path, 0)?.0
    } else if is_psd_ext(&ext) {
        crate::formats::psd::decode_psd(path)?
    } else if is_jxl_ext(&ext) {
        crate::formats::jxl::decode_jxl(path)?
    } else if crate::formats::raw_preview::is_raw_ext(&ext) {
        crate::formats::raw_preview::decode_raw_preview(path)?
    } else if is_wic_ext(&ext) {
        let (w, h, rgba, _, _) = crate::win_wic::decode_image_wic(path, 0)?;
        let img = RgbaImage::from_raw(w, h, rgba)
            .ok_or_else(|| "构造 WIC 缩略图失败".to_owned())?;
        return Ok(downscale_rgba_fast(w, h, img.as_raw(), max_edge));
    } else {
        match ImageReader::open(path)
            .map_err(|e| format!("无法打开文件: {e}"))
            .and_then(|r| {
                r.with_guessed_format()
                    .map_err(|e| format!("无法识别格式: {e}"))
            })
            .and_then(|r| r.decode().map_err(|e| format!("解码失败: {e}")))
        {
            Ok(i) => i,
            Err(orig_err) => {
                let (w, h, rgba, _, _) =
                    crate::win_wic::decode_image_wic(path, 0).map_err(|_| orig_err)?;
                let img = RgbaImage::from_raw(w, h, rgba)
                    .ok_or_else(|| "构造 WIC 缩略图失败".to_owned())?;
                return Ok(downscale_rgba_fast(w, h, img.as_raw(), max_edge));
            }
        }
    };

    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(downscale_rgba_fast(w, h, rgba.as_raw(), max_edge))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn test_load_image_and_thumbnail_png() {
        let mut path = std::env::temp_dir();
        path.push("rupic_unit_test_sample.png");
        let img = RgbaImage::from_pixel(160, 80, Rgba([20, 120, 220, 255]));
        img.save(&path).expect("save temp png");

        let decoded = load_image(&path, 0).expect("load_image");
        assert_eq!(decoded.width, 160);
        assert_eq!(decoded.height, 80);
        assert_eq!(decoded.page_count, 1);

        let (tw, th, _) = load_thumbnail(&path, 64).expect("load_thumbnail");
        assert_eq!(tw, 64);
        assert_eq!(th, 32);

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn test_load_tiff_8bit_16bit_12bit_range_and_multipage() {
        use tiff::encoder::colortype::{Gray16, Gray32Float, RGB8};
        use tiff::encoder::TiffEncoder;

        // 1) 8-bit RGB TIFF
        let p_rgb = std::env::temp_dir().join("rupic_unit_test_rgb8.tif");
        {
            let f = File::create(&p_rgb).expect("create rgb tif");
            let mut enc = TiffEncoder::new(f).expect("tiff encoder");
            let data = [255u8, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0];
            enc.write_image::<RGB8>(2, 2, &data).expect("write rgb8");
        }
        assert_eq!(read_image_dimensions(&p_rgb).expect("dims rgb8"), (2, 2));
        let dec = load_image(&p_rgb, 0).expect("load rgb8");
        assert_eq!((dec.width, dec.height, dec.page_count), (2, 2, 1));
        assert_eq!(&dec.rgba[0..4], &[255, 0, 0, 255]);
        let _ = std::fs::remove_file(p_rgb);

        // 2) 16-bit Gray TIFF containing 12-bit range values (0..=4095) should scale to bright white
        let p_12 = std::env::temp_dir().join("rupic_unit_test_gray12.tif");
        {
            let f = File::create(&p_12).expect("create gray12 tif");
            let mut enc = TiffEncoder::new(f).expect("tiff encoder");
            let data = [0u16, 2048, 4095, 4095];
            enc.write_image::<Gray16>(2, 2, &data).expect("write gray16");
        }
        let dec12 = load_image(&p_12, 0).expect("load gray12");
        assert!(dec12.rgba[12] >= 250, "expected 12-bit max pixel scaled near 255, got {}", dec12.rgba[12]);
        let _ = std::fs::remove_file(p_12);

        // 3) 32-bit Float Gray TIFF
        let p_f32 = std::env::temp_dir().join("rupic_unit_test_gray_f32.tif");
        {
            let f = File::create(&p_f32).expect("create f32 tif");
            let mut enc = TiffEncoder::new(f).expect("tiff encoder");
            let data = [0.0f32, 0.5, 1.0, 2.0];
            enc.write_image::<Gray32Float>(2, 2, &data).expect("write f32");
        }
        let dec_f32 = load_image(&p_f32, 0).expect("load f32");
        assert_eq!((dec_f32.width, dec_f32.height), (2, 2));
        assert_eq!(dec_f32.rgba[0], 0);
        assert_eq!(dec_f32.rgba[12], 255);
        let _ = std::fs::remove_file(p_f32);

        // 4) Multi-page TIFF (2 pages)
        let p_mp = std::env::temp_dir().join("rupic_unit_test_multipage.tiff");
        {
            let f = File::create(&p_mp).expect("create multipage tif");
            let mut enc = TiffEncoder::new(f).expect("tiff encoder");
            let p1 = [255u8, 0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0];
            let p2 = [0u8, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 255];
            enc.write_image::<RGB8>(2, 2, &p1).expect("write page 1");
            enc.write_image::<RGB8>(2, 2, &p2).expect("write page 2");
        }
        let d1 = load_image(&p_mp, 0).expect("load page 0");
        assert_eq!(d1.page_count, 2);
        assert_eq!(d1.current_page, 0);
        let d2 = load_image(&p_mp, 1).expect("load page 1");
        assert_eq!(d2.current_page, 1);
        assert_eq!(&d2.rgba[0..4], &[0, 0, 255, 255]);
        let _ = std::fs::remove_file(p_mp);
    }

    #[test]
    fn test_crop_orig_region() {
        let img = DecodedImage {
            width: 4,
            height: 4,
            orig_width: 4,
            orig_height: 4,
            rgba: vec![0; 4 * 4 * 4],
            orig_rgba: Some(vec![255; 4 * 4 * 4]),
            frames: Vec::new(),
            page_count: 1,
            current_page: 0,
            format_name: "PNG".to_owned(),
            file_size: 64,
            modified_display: None,
            exif: ExifSummary::default(),
            icc_profile: None,
        };
        let (w, h, buf, norm) = img.crop_orig_region([0.25, 0.25, 0.75, 0.75], 2048).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(buf.len(), 2 * 2 * 4);
        assert!((norm[0] - 0.25).abs() < 1e-4 && (norm[2] - 0.75).abs() < 1e-4);
    }

    #[test]
    fn test_compute_safe_display_edge() {
        assert_eq!(
            compute_safe_display_edge(1920, 1080, MAX_SAFE_TEXTURE_EDGE, MAX_SAFE_TEXTURE_PIXELS),
            None
        );
        assert_eq!(
            compute_safe_display_edge(16384, 1000, MAX_SAFE_TEXTURE_EDGE, MAX_SAFE_TEXTURE_PIXELS),
            Some(8192)
        );
        let huge = compute_safe_display_edge(
            12000,
            12000,
            MAX_SAFE_TEXTURE_EDGE,
            MAX_SAFE_TEXTURE_PIXELS,
        );
        assert!(huge.is_some() && huge.unwrap() < 8192);
    }

    #[test]
    fn test_load_svg() {
        let path = std::env::temp_dir().join("rupic_unit_test_sample.svg");
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60"><rect width="120" height="60" fill="red"/></svg>"#;
        std::fs::write(&path, svg).expect("write svg");

        assert_eq!(read_image_dimensions(&path).expect("svg dims"), (120, 60));
        let (tw, th, rgba) = load_thumbnail(&path, 64).expect("svg thumb");
        assert_eq!((tw, th), (64, 32));
        assert_eq!(rgba.len(), 64 * 32 * 4);
        assert!(rgba[0] > 200 && rgba[1] < 20 && rgba[2] < 20);
        let _ = std::fs::remove_file(path);
    }
}
