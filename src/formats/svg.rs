//! 纯 Rust SVG / SVGZ 矢量图渲染器（基于 resvg）

use std::path::Path;

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree};

pub fn read_svg_dimensions(path: &Path) -> Result<(u32, u32), String> {
    let data = std::fs::read(path).map_err(|e| format!("无法读取 SVG 文件: {e}"))?;
    let opt = Options::default();
    let tree = Tree::from_data(&data, &opt).map_err(|e| format!("SVG 解析失败: {e}"))?;
    let sz = tree.size();
    let w = sz.width().round().max(1.0) as u32;
    let h = sz.height().round().max(1.0) as u32;
    Ok((w, h))
}

pub fn decode_svg(path: &Path, max_edge: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let data = std::fs::read(path).map_err(|e| format!("无法读取 SVG 文件: {e}"))?;
    let opt = Options::default();
    let tree = Tree::from_data(&data, &opt).map_err(|e| format!("SVG 解析失败: {e}"))?;
    let sz = tree.size();
    let src_w = sz.width().max(1.0);
    let src_h = sz.height().max(1.0);

    let scale = if src_w.max(src_h) > max_edge as f32 || max_edge > 0 {
        max_edge as f32 / src_w.max(src_h)
    } else {
        1.0
    };
    let out_w = (src_w * scale).round().max(1.0) as u32;
    let out_h = (src_h * scale).round().max(1.0) as u32;

    let mut pixmap =
        Pixmap::new(out_w, out_h).ok_or_else(|| "创建 SVG 渲染画布失败".to_owned())?;
    let transform = Transform::from_scale(out_w as f32 / src_w, out_h as f32 / src_h);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // tiny_skia 输出 premultiplied RGBA，转换为 straight RGBA8
    let mut rgba = pixmap.take();
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3];
        if a > 0 && a < 255 {
            let inv = 255.0 / a as f32;
            px[0] = (px[0] as f32 * inv).clamp(0.0, 255.0) as u8;
            px[1] = (px[1] as f32 * inv).clamp(0.0, 255.0) as u8;
            px[2] = (px[2] as f32 * inv).clamp(0.0, 255.0) as u8;
        }
    }

    Ok((out_w, out_h, rgba))
}
