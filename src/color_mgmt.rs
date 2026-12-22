//! 纯 Rust ICC / sRGB 色彩管理模块（基于 qcms）
//! 解析图像内嵌 ICC Profile 的 desc 描述信息，并将 RGBA8 像素原地转换到 sRGB 色彩空间。

use std::sync::atomic::{AtomicBool, Ordering};

static ICC_ENABLED: AtomicBool = AtomicBool::new(true);

pub fn set_icc_enabled(enabled: bool) {
    ICC_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn is_icc_enabled() -> bool {
    ICC_ENABLED.load(Ordering::Relaxed)
}

/// 解析 ICC Profile 头中的 `desc` 标签，返回可读名称（如 "Display P3" / "sRGB IEC61966-2.1"）
pub fn parse_icc_description(icc_bytes: &[u8]) -> Option<String> {
    if icc_bytes.len() < 132 {
        return None;
    }
    let tag_count = u32::from_be_bytes([
        icc_bytes[128],
        icc_bytes[129],
        icc_bytes[130],
        icc_bytes[131],
    ]) as usize;
    let table_end = 132usize.checked_add(tag_count.checked_mul(12)?)?;
    if table_end > icc_bytes.len() {
        return Some("已嵌入 ICC".to_owned());
    }

    for i in 0..tag_count {
        let base = 132 + i * 12;
        if &icc_bytes[base..base + 4] != b"desc" {
            continue;
        }
        let offset = u32::from_be_bytes([
            icc_bytes[base + 4],
            icc_bytes[base + 5],
            icc_bytes[base + 6],
            icc_bytes[base + 7],
        ]) as usize;
        let size = u32::from_be_bytes([
            icc_bytes[base + 8],
            icc_bytes[base + 9],
            icc_bytes[base + 10],
            icc_bytes[base + 11],
        ]) as usize;
        let end = offset.checked_add(size)?;
        if end > icc_bytes.len() || size < 12 {
            break;
        }
        let tag_data = &icc_bytes[offset..end];
        let tag_type = &tag_data[0..4];

        // ICC v2 'desc' (textDescriptionType): 4B sig + 4B reserved + 4B ASCII len + ASCII bytes
        if tag_type == b"desc" && tag_data.len() >= 12 {
            let ascii_len = u32::from_be_bytes([
                tag_data[8],
                tag_data[9],
                tag_data[10],
                tag_data[11],
            ]) as usize;
            let str_end = 12usize.saturating_add(ascii_len).min(tag_data.len());
            let raw = &tag_data[12..str_end];
            let s = String::from_utf8_lossy(raw)
                .trim_end_matches('\0')
                .trim()
                .to_owned();
            if !s.is_empty() {
                return Some(s);
            }
        }

        // ICC v4 'mluc' (multiLocalizedUnicodeType)
        if tag_type == b"mluc" && tag_data.len() >= 28 {
            let count = u32::from_be_bytes([
                tag_data[8],
                tag_data[9],
                tag_data[10],
                tag_data[11],
            ]) as usize;
            if count > 0 {
                let rec_len = u32::from_be_bytes([
                    tag_data[20],
                    tag_data[21],
                    tag_data[22],
                    tag_data[23],
                ]) as usize;
                let rec_off = u32::from_be_bytes([
                    tag_data[24],
                    tag_data[25],
                    tag_data[26],
                    tag_data[27],
                ]) as usize;
                if let Some(rec_end) = rec_off.checked_add(rec_len) {
                    if rec_end <= tag_data.len() && rec_len >= 2 {
                        let utf16: Vec<u16> = tag_data[rec_off..rec_end]
                            .chunks_exact(2)
                            .map(|c| u16::from_be_bytes([c[0], c[1]]))
                            .collect();
                        let s = String::from_utf16_lossy(&utf16)
                            .trim_end_matches('\0')
                            .trim()
                            .to_owned();
                        if !s.is_empty() {
                            return Some(s);
                        }
                    }
                }
            }
        }
    }

    Some("已嵌入 ICC".to_owned())
}

/// 将带内嵌 ICC Profile 的 RGBA8 图像原地转换到 sRGB 色彩空间
pub fn convert_rgba_icc_to_srgb(rgba: &mut [u8], icc_bytes: &[u8]) -> bool {
    if !is_icc_enabled() || icc_bytes.len() < 128 || rgba.is_empty() {
        return false;
    }
    let Some(src_profile) = qcms::Profile::new_from_slice(icc_bytes, false) else {
        return false;
    };
    let srgb_profile = qcms::Profile::new_sRGB();
    let Some(transform) = qcms::Transform::new(
        &src_profile,
        &srgb_profile,
        qcms::DataType::RGBA8,
        qcms::Intent::Perceptual,
    ) else {
        return false;
    };
    transform.apply(rgba);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_icc_v2_desc() {
        let mut icc = vec![0u8; 256];
        // tag_count = 1 at offset 128
        icc[128..132].copy_from_slice(&1u32.to_be_bytes());
        // tag signature 'desc', offset 144, size 48
        icc[132..136].copy_from_slice(b"desc");
        icc[136..140].copy_from_slice(&144u32.to_be_bytes());
        icc[140..144].copy_from_slice(&48u32.to_be_bytes());
        // 'desc' tag data at 144
        let label = b"Display P3\0";
        icc[144..148].copy_from_slice(b"desc");
        icc[152..156].copy_from_slice(&(label.len() as u32).to_be_bytes());
        icc[156..156 + label.len()].copy_from_slice(label);

        assert_eq!(parse_icc_description(&icc), Some("Display P3".to_owned()));
    }

    #[test]
    fn test_invalid_icc_does_not_panic() {
        let mut rgba = vec![100u8, 150, 200, 255];
        assert!(!convert_rgba_icc_to_srgb(&mut rgba, b"not an icc profile"));
        assert_eq!(rgba, vec![100u8, 150, 200, 255]);
    }
}
