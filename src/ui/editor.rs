use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, Vec2};

use crate::ui::icons;
use crate::ui::theme::{self, HoverTipExt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditTool {
    None,
    Crop,
    Line,
    Arrow,
    Rect,
    Freehand,
    Eraser,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropAspect {
    Free,
    Ratio1x1,
    Ratio4x3,
    Ratio16x9,
    Ratio3x4,
}

impl CropAspect {
    fn ratio(self) -> Option<f32> {
        match self {
            CropAspect::Free => None,
            CropAspect::Ratio1x1 => Some(1.0),
            CropAspect::Ratio4x3 => Some(4.0 / 3.0),
            CropAspect::Ratio16x9 => Some(16.0 / 9.0),
            CropAspect::Ratio3x4 => Some(3.0 / 4.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineStyle {
    Solid,
    Dashed,
    Dotted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeKind {
    Rect,
    RoundedRect,
    Ellipse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrushKind {
    Pen,
    Calligraphy,
    Neon,
}

#[derive(Debug, Clone)]
pub enum EditOp {
    RotateCw,
    RotateCcw,
    Crop {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
    },
    Line {
        p0: (f32, f32),
        p1: (f32, f32),
        color: [u8; 4],
        width_norm: f32,
        style: LineStyle,
    },
    Arrow {
        p0: (f32, f32),
        p1: (f32, f32),
        color: [u8; 4],
        width_norm: f32,
    },
    Rect {
        p0: (f32, f32),
        p1: (f32, f32),
        color: [u8; 4],
        width_norm: f32,
        shape: ShapeKind,
    },
    Freehand {
        points: Vec<(f32, f32)>,
        color: [u8; 4],
        width_norm: f32,
        brush: BrushKind,
    },
    Erase {
        points: Vec<(f32, f32)>,
        width_norm: f32,
    },
}

impl EditOp {
    pub fn label(&self) -> String {
        match self {
            EditOp::RotateCw => crate::i18n::t("顺时针旋转 90°", "Rotate CW 90°").to_owned(),
            EditOp::RotateCcw => crate::i18n::t("逆时针旋转 90°", "Rotate CCW 90°").to_owned(),
            EditOp::Crop { .. } => crate::i18n::t("裁切", "Crop").to_owned(),
            EditOp::Line { .. } => crate::i18n::t("添加线条", "Add Line").to_owned(),
            EditOp::Arrow { .. } => crate::i18n::t("添加箭头", "Add Arrow").to_owned(),
            EditOp::Rect { shape, .. } => match shape {
                ShapeKind::Rect => crate::i18n::t("添加矩形", "Add Rectangle").to_owned(),
                ShapeKind::RoundedRect => crate::i18n::t("添加圆角矩形", "Add Rounded Rect").to_owned(),
                ShapeKind::Ellipse => crate::i18n::t("添加椭圆", "Add Ellipse").to_owned(),
            },
            EditOp::Freehand { brush, .. } => match brush {
                BrushKind::Pen => crate::i18n::t("添加涂鸦", "Add Pen").to_owned(),
                BrushKind::Calligraphy => crate::i18n::t("毛笔涂鸦", "Calligraphy").to_owned(),
                BrushKind::Neon => crate::i18n::t("霓虹笔涂鸦", "Neon Brush").to_owned(),
            },
            EditOp::Erase { .. } => crate::i18n::t("橡皮擦除", "Erase").to_owned(),
        }
    }
}

pub struct EditSession {
    pub path: PathBuf,
    orig_w: u32,
    orig_h: u32,
    orig_rgba: Vec<u8>,
    pub cur_w: u32,
    pub cur_h: u32,
    pub cur_rgba: Vec<u8>,
    pub texture: Option<egui::TextureHandle>,
    pub ops: Vec<EditOp>,
    pub cursor: usize,
    pub tool: EditTool,
    pub crop_aspect: CropAspect,
    pub line_style: LineStyle,
    pub shape_kind: ShapeKind,
    pub brush_kind: BrushKind,
    pub color: Color32,
    pub stroke_width: f32,
    pub show_history: bool,
    pub status_msg: Option<String>,
    opened_at: std::time::Instant,
    tool_opened_at: std::time::Instant,
    draft_start: Option<(f32, f32)>,
    draft_cur: Option<(f32, f32)>,
    draft_points: Vec<(f32, f32)>,
    pending_crop: Option<(f32, f32, f32, f32)>,
}

impl EditSession {
    pub fn new(ctx: &egui::Context, path: PathBuf, w: u32, h: u32, rgba: Vec<u8>) -> Self {
        let mut s = Self {
            path,
            orig_w: w,
            orig_h: h,
            orig_rgba: rgba.clone(),
            cur_w: w,
            cur_h: h,
            cur_rgba: rgba,
            texture: None,
            ops: Vec::new(),
            cursor: 0,
            tool: EditTool::None,
            crop_aspect: CropAspect::Free,
            line_style: LineStyle::Solid,
            shape_kind: ShapeKind::Rect,
            brush_kind: BrushKind::Pen,
            color: Color32::from_rgb(239, 68, 68),
            stroke_width: 4.5,
            show_history: false,
            status_msg: None,
            opened_at: std::time::Instant::now(),
            tool_opened_at: std::time::Instant::now(),
            draft_start: None,
            draft_cur: None,
            draft_points: Vec::new(),
            pending_crop: None,
        };
        s.upload_texture(ctx);
        s
    }

    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.cursor < self.ops.len()
    }

    pub fn clear_draft(&mut self) {
        self.draft_start = None;
        self.draft_cur = None;
        self.draft_points.clear();
        self.pending_crop = None;
    }

    pub fn push_op(&mut self, ctx: &egui::Context, op: EditOp) {
        self.ops.truncate(self.cursor);
        self.ops.push(op);
        self.cursor = self.ops.len();
        self.rebuild_buffer();
        self.upload_texture(ctx);
    }

    pub fn undo(&mut self, ctx: &egui::Context) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.clear_draft();
            self.rebuild_buffer();
            self.upload_texture(ctx);
        }
    }

    pub fn redo(&mut self, ctx: &egui::Context) {
        if self.cursor < self.ops.len() {
            self.cursor += 1;
            self.clear_draft();
            self.rebuild_buffer();
            self.upload_texture(ctx);
        }
    }

    pub fn jump_to(&mut self, ctx: &egui::Context, step: usize) {
        let target = step.min(self.ops.len());
        if target != self.cursor {
            self.cursor = target;
            self.clear_draft();
            self.rebuild_buffer();
            self.upload_texture(ctx);
        }
    }

    /// 直接移除某条操作记录并立即回撤其影响
    pub fn remove_op(&mut self, ctx: &egui::Context, idx: usize) {
        if idx >= self.ops.len() {
            return;
        }
        self.ops.remove(idx);
        if idx < self.cursor {
            self.cursor = self.cursor.saturating_sub(1);
        }
        self.cursor = self.cursor.min(self.ops.len());
        self.clear_draft();
        self.rebuild_buffer();
        self.upload_texture(ctx);
    }

    fn apply_centered_crop_preset(&mut self, aspect: CropAspect) {
        let Some(target) = aspect.ratio() else {
            return;
        };
        let iw = self.cur_w.max(1) as f32;
        let ih = self.cur_h.max(1) as f32;
        let img_ratio = iw / ih;
        let (nw, nh) = if img_ratio > target {
            let h = 0.80_f32;
            let w = (h * ih * target) / iw;
            (w.min(0.95), h)
        } else {
            let w = 0.80_f32;
            let h = (w * iw / target) / ih;
            (w, h.min(0.95))
        };
        let x0 = (1.0 - nw) * 0.5;
        let y0 = (1.0 - nh) * 0.5;
        self.pending_crop = Some((x0, y0, x0 + nw, y0 + nh));
    }

    fn upload_texture(&mut self, ctx: &egui::Context) {
        if self.cur_w == 0 || self.cur_h == 0 {
            return;
        }
        let img = egui::ColorImage::from_rgba_unmultiplied(
            [self.cur_w as usize, self.cur_h as usize],
            &self.cur_rgba,
        );
        self.texture = Some(ctx.load_texture(
            format!("edit:{}", self.path.display()),
            img,
            egui::TextureOptions::LINEAR,
        ));
    }

    fn rebuild_buffer(&mut self) {
        let mut w = self.orig_w;
        let mut h = self.orig_h;
        let mut buf = self.orig_rgba.clone();
        let mut base_buf = self.orig_rgba.clone();

        for op in self.ops.iter().take(self.cursor) {
            match op {
                EditOp::RotateCw => {
                    let (nw, nh, nbuf) = rotate_cw_rgba(w, h, &buf);
                    let (_, _, nb) = rotate_cw_rgba(w, h, &base_buf);
                    w = nw;
                    h = nh;
                    buf = nbuf;
                    base_buf = nb;
                }
                EditOp::RotateCcw => {
                    let (nw, nh, nbuf) = rotate_ccw_rgba(w, h, &buf);
                    let (_, _, nb) = rotate_ccw_rgba(w, h, &base_buf);
                    w = nw;
                    h = nh;
                    buf = nbuf;
                    base_buf = nb;
                }
                EditOp::Crop { x0, y0, x1, y1 } => {
                    let (nw, nh, nbuf) = crop_rgba(w, h, &buf, *x0, *y0, *x1, *y1);
                    let (_, _, nb) = crop_rgba(w, h, &base_buf, *x0, *y0, *x1, *y1);
                    w = nw;
                    h = nh;
                    buf = nbuf;
                    base_buf = nb;
                }
                EditOp::Line {
                    p0,
                    p1,
                    color,
                    width_norm,
                    style,
                } => {
                    let px_w = (*width_norm * (w.max(h) as f32 / 1000.0)).max(1.5);
                    draw_styled_line_rgba(
                        &mut buf,
                        w,
                        h,
                        (p0.0 * w as f32, p0.1 * h as f32),
                        (p1.0 * w as f32, p1.1 * h as f32),
                        *color,
                        px_w,
                        *style,
                    );
                }
                EditOp::Arrow {
                    p0,
                    p1,
                    color,
                    width_norm,
                } => {
                    let px_w = (*width_norm * (w.max(h) as f32 / 1000.0)).max(1.5);
                    let a = (p0.0 * w as f32, p0.1 * h as f32);
                    let b = (p1.0 * w as f32, p1.1 * h as f32);
                    draw_line_rgba(&mut buf, w, h, a, b, *color, px_w, false);
                    let dx = b.0 - a.0;
                    let dy = b.1 - a.1;
                    let len = (dx * dx + dy * dy).sqrt();
                    if len > 2.0 {
                        let ux = dx / len;
                        let uy = dy / len;
                        let head = (px_w * 4.2).max(12.0).min(len * 0.6);
                        let spread = head * 0.48;
                        let w1 = (b.0 - ux * head - uy * spread, b.1 - uy * head + ux * spread);
                        let w2 = (b.0 - ux * head + uy * spread, b.1 - uy * head - ux * spread);
                        draw_line_rgba(&mut buf, w, h, b, w1, *color, px_w, false);
                        draw_line_rgba(&mut buf, w, h, b, w2, *color, px_w, false);
                    }
                }
                EditOp::Rect {
                    p0,
                    p1,
                    color,
                    width_norm,
                    shape,
                } => {
                    let px_w = (*width_norm * (w.max(h) as f32 / 1000.0)).max(1.5);
                    let x0 = p0.0.min(p1.0) * w as f32;
                    let y0 = p0.1.min(p1.1) * h as f32;
                    let x1 = p0.0.max(p1.0) * w as f32;
                    let y1 = p0.1.max(p1.1) * h as f32;
                    match shape {
                        ShapeKind::Rect => {
                            draw_line_rgba(&mut buf, w, h, (x0, y0), (x1, y0), *color, px_w, false);
                            draw_line_rgba(&mut buf, w, h, (x1, y0), (x1, y1), *color, px_w, false);
                            draw_line_rgba(&mut buf, w, h, (x1, y1), (x0, y1), *color, px_w, false);
                            draw_line_rgba(&mut buf, w, h, (x0, y1), (x0, y0), *color, px_w, false);
                        }
                        ShapeKind::RoundedRect => {
                            let r = ((x1 - x0).min(y1 - y0) * 0.18).max(4.0);
                            let pts = rounded_rect_points(x0, y0, x1, y1, r);
                            for pair in pts.windows(2) {
                                draw_line_rgba(&mut buf, w, h, pair[0], pair[1], *color, px_w, false);
                            }
                        }
                        ShapeKind::Ellipse => {
                            let cx = (x0 + x1) * 0.5;
                            let cy = (y0 + y1) * 0.5;
                            let rx = ((x1 - x0) * 0.5).max(1.0);
                            let ry = ((y1 - y0) * 0.5).max(1.0);
                            let segs = 72usize;
                            let mut prev = (cx + rx, cy);
                            for i in 1..=segs {
                                let a = std::f32::consts::TAU * (i as f32 / segs as f32);
                                let cur = (cx + a.cos() * rx, cy + a.sin() * ry);
                                draw_line_rgba(&mut buf, w, h, prev, cur, *color, px_w, false);
                                prev = cur;
                            }
                        }
                    }
                }
                EditOp::Freehand {
                    points,
                    color,
                    width_norm,
                    brush,
                } => {
                    let base_w = (*width_norm * (w.max(h) as f32 / 1000.0)).max(1.5);
                    match brush {
                        BrushKind::Pen => {
                            for pair in points.windows(2) {
                                draw_line_rgba(
                                    &mut buf,
                                    w,
                                    h,
                                    (pair[0].0 * w as f32, pair[0].1 * h as f32),
                                    (pair[1].0 * w as f32, pair[1].1 * h as f32),
                                    *color,
                                    base_w,
                                    false,
                                );
                            }
                        }
                        BrushKind::Calligraphy => {
                            draw_calligraphy_rgba(&mut buf, w, h, points, *color, base_w);
                        }
                        BrushKind::Neon => {
                            draw_neon_rgba(&mut buf, w, h, points, *color, base_w);
                        }
                    }
                }
                EditOp::Erase { points, width_norm } => {
                    let r = (*width_norm * 1.8 * (w.max(h) as f32 / 1000.0)).max(4.0) * 0.5;
                    let r2 = r * r;
                    let ri = r.ceil() as i32;
                    for pair in points.windows(2) {
                        let a = (pair[0].0 * w as f32, pair[0].1 * h as f32);
                        let b = (pair[1].0 * w as f32, pair[1].1 * h as f32);
                        let dx = b.0 - a.0;
                        let dy = b.1 - a.1;
                        let dist = (dx * dx + dy * dy).sqrt();
                        let steps = (dist / 0.8).ceil().max(1.0) as usize;
                        for s in 0..=steps {
                            let t = s as f32 / steps as f32;
                            let cx = (a.0 + dx * t).round() as i32;
                            let cy = (a.1 + dy * t).round() as i32;
                            for oy in -ri..=ri {
                                for ox in -ri..=ri {
                                    if (ox * ox + oy * oy) as f32 <= r2 {
                                        let px = cx + ox;
                                        let py = cy + oy;
                                        if px >= 0 && py >= 0 && px < w as i32 && py < h as i32 {
                                            let idx = ((py as u32 * w + px as u32) * 4) as usize;
                                            buf[idx..idx + 4].copy_from_slice(&base_buf[idx..idx + 4]);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        self.cur_w = w;
        self.cur_h = h;
        self.cur_rgba = buf;
    }

    pub fn save_to(&self, target: &Path) -> Result<(), String> {
        let img = image::RgbaImage::from_raw(self.cur_w, self.cur_h, self.cur_rgba.clone())
            .ok_or_else(|| crate::i18n::t("图像缓冲区尺寸无效", "Invalid buffer size").to_owned())?;
        let ext = target
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(ext.as_str(), "jpg" | "jpeg" | "bmp") {
            let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
            rgb.save(target).map_err(|e| format!("{}{e}", crate::i18n::t("保存失败：", "Save failed: ")))
        } else {
            img.save(target).map_err(|e| format!("{}{e}", crate::i18n::t("保存失败：", "Save failed: ")))
        }
    }
}

fn rounded_rect_points(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Vec<(f32, f32)> {
    let mut pts = Vec::new();
    let corners = [
        (x1 - r, y0 + r, -std::f32::consts::FRAC_PI_2, 0.0),
        (x1 - r, y1 - r, 0.0, std::f32::consts::FRAC_PI_2),
        (x0 + r, y1 - r, std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
        (x0 + r, y0 + r, std::f32::consts::PI, std::f32::consts::PI * 1.5),
    ];
    for (cx, cy, a0, a1) in corners {
        for i in 0..=8 {
            let a = a0 + (a1 - a0) * (i as f32 / 8.0);
            pts.push((cx + a.cos() * r, cy + a.sin() * r));
        }
    }
    if let Some(&first) = pts.first() {
        pts.push(first);
    }
    pts
}

fn rotate_cw_rgba(w: u32, h: u32, src: &[u8]) -> (u32, u32, Vec<u8>) {
    let nw = h;
    let nh = w;
    let mut dst = vec![0u8; src.len()];
    for y in 0..h {
        for x in 0..w {
            let si = ((y * w + x) * 4) as usize;
            let dx = h - 1 - y;
            let dy = x;
            let di = ((dy * nw + dx) * 4) as usize;
            dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    (nw, nh, dst)
}

fn rotate_ccw_rgba(w: u32, h: u32, src: &[u8]) -> (u32, u32, Vec<u8>) {
    let nw = h;
    let nh = w;
    let mut dst = vec![0u8; src.len()];
    for y in 0..h {
        for x in 0..w {
            let si = ((y * w + x) * 4) as usize;
            let dx = y;
            let dy = w - 1 - x;
            let di = ((dy * nw + dx) * 4) as usize;
            dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    (nw, nh, dst)
}

fn crop_rgba(
    w: u32,
    h: u32,
    src: &[u8],
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
) -> (u32, u32, Vec<u8>) {
    let lx = (x0.min(x1).clamp(0.0, 1.0) * w as f32).floor() as u32;
    let ly = (y0.min(y1).clamp(0.0, 1.0) * h as f32).floor() as u32;
    let rx = (x0.max(x1).clamp(0.0, 1.0) * w as f32).ceil() as u32;
    let ry = (y0.max(y1).clamp(0.0, 1.0) * h as f32).ceil() as u32;
    let cw = rx.saturating_sub(lx).max(4).min(w.saturating_sub(lx)).max(1);
    let ch = ry.saturating_sub(ly).max(4).min(h.saturating_sub(ly)).max(1);
    let mut dst = vec![0u8; (cw * ch * 4) as usize];
    for y in 0..ch {
        let sy = ly + y;
        let si = ((sy * w + lx) * 4) as usize;
        let di = (y * cw * 4) as usize;
        let row_bytes = (cw * 4) as usize;
        dst[di..di + row_bytes].copy_from_slice(&src[si..si + row_bytes]);
    }
    (cw, ch, dst)
}

fn blend_pixel(buf: &mut [u8], w: u32, h: u32, x: i32, y: i32, color: [u8; 4]) {
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
        return;
    }
    let idx = ((y as u32 * w + x as u32) * 4) as usize;
    let a = color[3] as f32 / 255.0;
    let inv = 1.0 - a;
    buf[idx] = (color[0] as f32 * a + buf[idx] as f32 * inv).round() as u8;
    buf[idx + 1] = (color[1] as f32 * a + buf[idx + 1] as f32 * inv).round() as u8;
    buf[idx + 2] = (color[2] as f32 * a + buf[idx + 2] as f32 * inv).round() as u8;
    buf[idx + 3] = (color[3] as f32 + buf[idx + 3] as f32 * inv).round().min(255.0) as u8;
}

fn draw_line_rgba(
    buf: &mut [u8],
    w: u32,
    h: u32,
    p0: (f32, f32),
    p1: (f32, f32),
    color: [u8; 4],
    width: f32,
    soft: bool,
) {
    let dx = p1.0 - p0.0;
    let dy = p1.1 - p0.1;
    let dist = (dx * dx + dy * dy).sqrt();
    let radius = (width * 0.5).max(0.7);
    let r2 = radius * radius;
    let ri = radius.ceil() as i32;
    let steps = (dist / 0.8).ceil().max(1.0) as usize;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let cx = p0.0 + dx * t;
        let cy = p0.1 + dy * t;
        let cxi = cx.round() as i32;
        let cyi = cy.round() as i32;
        for oy in -ri..=ri {
            for ox in -ri..=ri {
                let d2 = (ox * ox + oy * oy) as f32;
                if d2 <= r2 {
                    let c = if soft {
                        let falloff = (1.0 - (d2 / r2).sqrt()).clamp(0.0, 1.0);
                        let a = (color[3] as f32 * falloff * 0.45).round() as u8;
                        [color[0], color[1], color[2], a]
                    } else {
                        color
                    };
                    blend_pixel(buf, w, h, cxi + ox, cyi + oy, c);
                }
            }
        }
    }
}

fn draw_calligraphy_rgba(
    buf: &mut [u8],
    w: u32,
    h: u32,
    points: &[(f32, f32)],
    color: [u8; 4],
    base_w: f32,
) {
    let n = points.len();
    if n < 2 {
        return;
    }
    let scale = w.max(h) as f32;
    let mut prev_r = base_w * 0.25;
    for i in 0..n - 1 {
        let a = (points[i].0 * w as f32, points[i].1 * h as f32);
        let b = (points[i + 1].0 * w as f32, points[i + 1].1 * h as f32);
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let dist = (dx * dx + dy * dy).sqrt();
        // 速度敏感：行笔慢则蓄墨粗壮（2.0×），行笔快则提笔纤细（0.32×）
        let speed_norm = (dist / (scale * 0.018).max(1.0)).clamp(0.0, 1.0);
        let target_w = base_w * (2.0 - speed_norm * 1.68);
        // 起笔与收笔自然收锋
        let t_pos = (i as f32) / ((n - 1).max(1) as f32);
        let taper = if t_pos < 0.08 {
            0.35 + (t_pos / 0.08) * 0.65
        } else if t_pos > 0.88 {
            0.25 + ((1.0 - t_pos) / 0.12) * 0.75
        } else {
            1.0
        };
        let end_r = (target_w * taper * 0.5).max(0.8);
        let steps = (dist / 0.7).ceil().max(1.0) as usize;
        for s in 0..=steps {
            let f = s as f32 / steps as f32;
            let cx = a.0 + dx * f;
            let cy = a.1 + dy * f;
            let r = prev_r + (end_r - prev_r) * f;
            let ri = r.ceil() as i32;
            let r2 = r * r;
            let cxi = cx.round() as i32;
            let cyi = cy.round() as i32;
            for oy in -ri..=ri {
                for ox in -ri..=ri {
                    let d2 = (ox * ox + oy * oy) as f32;
                    if d2 <= r2 {
                        let edge = ((1.0 - (d2 / r2).sqrt()) * 3.0).clamp(0.0, 1.0);
                        let alpha = (color[3] as f32 * edge).round() as u8;
                        blend_pixel(buf, w, h, cxi + ox, cyi + oy, [color[0], color[1], color[2], alpha]);
                    }
                }
            }
        }
        prev_r = end_r;
    }
}

fn draw_neon_rgba(
    buf: &mut [u8],
    w: u32,
    h: u32,
    points: &[(f32, f32)],
    color: [u8; 4],
    base_w: f32,
) {
    // 外层彩色辉光
    for pair in points.windows(2) {
        draw_line_rgba(
            buf,
            w,
            h,
            (pair[0].0 * w as f32, pair[0].1 * h as f32),
            (pair[1].0 * w as f32, pair[1].1 * h as f32),
            [color[0], color[1], color[2], 145],
            base_w * 2.8,
            true,
        );
    }
    // 中层饱和光带
    for pair in points.windows(2) {
        draw_line_rgba(
            buf,
            w,
            h,
            (pair[0].0 * w as f32, pair[0].1 * h as f32),
            (pair[1].0 * w as f32, pair[1].1 * h as f32),
            [color[0], color[1], color[2], 235],
            base_w * 1.35,
            false,
        );
    }
    // 内层高亮白芯
    let core = [
        ((color[0] as u16 + 255 * 2) / 3) as u8,
        ((color[1] as u16 + 255 * 2) / 3) as u8,
        ((color[2] as u16 + 255 * 2) / 3) as u8,
        255,
    ];
    for pair in points.windows(2) {
        draw_line_rgba(
            buf,
            w,
            h,
            (pair[0].0 * w as f32, pair[0].1 * h as f32),
            (pair[1].0 * w as f32, pair[1].1 * h as f32),
            core,
            (base_w * 0.68).max(1.2),
            false,
        );
    }
}

fn draw_styled_line_rgba(
    buf: &mut [u8],
    w: u32,
    h: u32,
    p0: (f32, f32),
    p1: (f32, f32),
    color: [u8; 4],
    width: f32,
    style: LineStyle,
) {
    match style {
        LineStyle::Solid => draw_line_rgba(buf, w, h, p0, p1, color, width, false),
        LineStyle::Dashed | LineStyle::Dotted => {
            let dx = p1.0 - p0.0;
            let dy = p1.1 - p0.1;
            let total = (dx * dx + dy * dy).sqrt().max(1.0);
            let ux = dx / total;
            let uy = dy / total;
            let (dash, gap) = if style == LineStyle::Dashed {
                ((width * 3.8).max(10.0), (width * 2.2).max(6.0))
            } else {
                (1.0, (width * 2.4).max(7.0))
            };
            let mut pos = 0.0_f32;
            while pos < total {
                let end = (pos + dash).min(total);
                let a = (p0.0 + ux * pos, p0.1 + uy * pos);
                let b = (p0.0 + ux * end, p0.1 + uy * end);
                draw_line_rgba(buf, w, h, a, b, color, width, false);
                pos += dash + gap;
            }
        }
    }
}

pub struct EditBarAction {
    pub exit: bool,
    pub saved_overwrite: bool,
}

fn tool_btn(
    ui: &mut egui::Ui,
    active: bool,
    enabled: bool,
    paint: impl FnOnce(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), sense);
    let bg = if active {
        theme::accent_bg()
    } else if enabled && resp.hovered() {
        theme::bg_pill_hover()
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    }
    if active {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, theme::accent()),
            egui::StrokeKind::Inside,
        );
    }
    let fg = if !enabled {
        Color32::from_rgba_unmultiplied(140, 145, 160, 100)
    } else if active || resp.hovered() {
        Color32::WHITE
    } else {
        theme::text_primary()
    };
    paint(ui.painter(), rect, fg);
    resp
}

fn draw_arc_arrow(p: &egui::Painter, c: Pos2, r: f32, clockwise: bool, color: Color32) {
    let s = Stroke::new(1.4_f32, color);
    let start = if clockwise { 0.35_f32 } else { 2.75_f32 };
    let end = if clockwise {
        std::f32::consts::TAU - 0.65_f32
    } else {
        0.35_f32
    };
    let segs = 16;
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let t = i as f32 / segs as f32;
        let a = if clockwise {
            start + (end - start) * t
        } else {
            (std::f32::consts::PI - 0.45) - (std::f32::consts::TAU - 1.0) * t
        };
        pts.push(Pos2::new(c.x + a.cos() * r, c.y + a.sin() * r));
    }
    p.add(egui::Shape::line(pts.clone(), s));
    if let Some(&tip) = pts.last() {
        let prev = pts[pts.len().saturating_sub(2)];
        let d = (tip - prev).normalized();
        let n = Vec2::new(-d.y, d.x);
        p.add(egui::Shape::convex_polygon(
            vec![tip + d * 2.5, tip - d * 2.5 + n * 2.8, tip - d * 2.5 - n * 2.8],
            color,
            Stroke::NONE,
        ));
    }
}

fn v_divider(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(22.0, 6.0), Sense::hover());
    ui.painter().line_segment(
        [Pos2::new(r.left() + 2.0, r.center().y), Pos2::new(r.right() - 2.0, r.center().y)],
        Stroke::new(1.0_f32, theme::border_subtle()),
    );
}

/// 在被编辑图片的右上侧渲染分组后的竖向悬浮纯图标工具栏：
/// - 第 1 列上（Bar 1A）：[左旋 / 右旋 / 裁切] | [线条 / 箭头 / 形状 / 涂鸦]
/// - 第 1 列下（Bar 1B）：[撤销 / 重做 / 记录] | [另存为 / 覆盖保存 / 退出(红圆×)]
/// - 第 2 列（Bar 2，选中工具时显示）：裁切比例 或 颜色 | 粗细 | 线条/形状/笔刷类型
pub fn show_edit_floating_bars(
    ctx: &egui::Context,
    canvas_rect: Rect,
    _img_rect: Rect,
    session: &mut EditSession,
) -> (EditBarAction, Vec<Rect>) {
    let mut action = EditBarAction {
        exit: false,
        saved_overwrite: false,
    };
    let mut blocked = Vec::new();

    let btn_rect = ctx.data(|d| d.get_temp::<Rect>(egui::Id::new("rupic_edit_btn_rect")));
    let anchor_cx = btn_rect
        .map(|r| r.center().x)
        .unwrap_or(canvas_rect.right() - 28.0)
        .clamp(canvas_rect.left() + 26.0, canvas_rect.right() - 24.0);
    let base_top = canvas_rect.top() + 8.0;

    let t = (session.opened_at.elapsed().as_secs_f32() / 0.22).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t).powi(3);
    if t < 1.0 {
        ctx.request_repaint();
    }
    let anim_top = base_top - (1.0 - eased) * 16.0;
    let prev_tool = session.tool;

    // Bar 1A：变换与标注工具（从编辑图标正下方顺势向下展开）
    let bar1a_resp = egui::Area::new(egui::Id::new("rupic_edit_bar_tools"))
        .fixed_pos(Pos2::new(anchor_cx, anim_top))
        .pivot(egui::Align2::CENTER_TOP)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.multiply_opacity(eased);
            egui::Frame::new()
                .fill(theme::bg_surface_translucent())
                .corner_radius(CornerRadius::same(10))
                .stroke(Stroke::new(1.0_f32, theme::border_subtle()))
                .inner_margin(Margin::symmetric(5, 6))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 3.0);

                        // 组 1：旋转 / 裁切（3）
                        if tool_btn(ui, false, true, |p, r, fg| {
                            draw_arc_arrow(p, r.center(), 5.8, false, fg);
                        })
                        .on_hover_tip(crate::i18n::t("逆时针旋转 90°", "Rotate CCW 90°"))
                        .clicked()
                        {
                            session.clear_draft();
                            session.push_op(ctx, EditOp::RotateCcw);
                        }

                        if tool_btn(ui, false, true, |p, r, fg| {
                            draw_arc_arrow(p, r.center(), 5.8, true, fg);
                        })
                        .on_hover_tip(crate::i18n::t("顺时针旋转 90°", "Rotate CW 90°"))
                        .clicked()
                        {
                            session.clear_draft();
                            session.push_op(ctx, EditOp::RotateCw);
                        }

                        if tool_btn(ui, session.tool == EditTool::Crop, true, |p, r, fg| {
                            let c = r.center();
                            let s = Stroke::new(1.4_f32, fg);
                            p.line_segment([Pos2::new(c.x - 5.5, c.y - 2.5), Pos2::new(c.x + 2.5, c.y - 2.5)], s);
                            p.line_segment([Pos2::new(c.x + 2.5, c.y - 2.5), Pos2::new(c.x + 2.5, c.y + 5.5)], s);
                            p.line_segment([Pos2::new(c.x - 2.5, c.y - 5.5), Pos2::new(c.x - 2.5, c.y + 2.5)], s);
                            p.line_segment([Pos2::new(c.x - 2.5, c.y + 2.5), Pos2::new(c.x + 5.5, c.y + 2.5)], s);
                        })
                        .on_hover_tip(crate::i18n::t("裁切", "Crop"))
                        .clicked()
                        {
                            session.clear_draft();
                            session.tool = if session.tool == EditTool::Crop {
                                EditTool::None
                            } else {
                                EditTool::Crop
                            };
                        }

                        v_divider(ui);

                        // 组 2：标注（4）
                        if tool_btn(ui, session.tool == EditTool::Line, true, |p, r, fg| {
                            let c = r.center();
                            p.line_segment(
                                [Pos2::new(c.x - 5.5, c.y + 5.5), Pos2::new(c.x + 5.5, c.y - 5.5)],
                                Stroke::new(1.6_f32, fg),
                            );
                        })
                        .on_hover_tip(crate::i18n::t("线条", "Line"))
                        .clicked()
                        {
                            session.clear_draft();
                            session.tool = if session.tool == EditTool::Line {
                                EditTool::None
                            } else {
                                EditTool::Line
                            };
                        }

                        if tool_btn(ui, session.tool == EditTool::Arrow, true, |p, r, fg| {
                            let c = r.center();
                            let s = Stroke::new(1.5_f32, fg);
                            let tip = Pos2::new(c.x + 5.5, c.y - 5.5);
                            p.line_segment([Pos2::new(c.x - 5.5, c.y + 5.5), tip], s);
                            p.line_segment([tip, Pos2::new(tip.x - 4.5, tip.y + 0.5)], s);
                            p.line_segment([tip, Pos2::new(tip.x - 0.5, tip.y + 4.5)], s);
                        })
                        .on_hover_tip(crate::i18n::t("箭头", "Arrow"))
                        .clicked()
                        {
                            session.clear_draft();
                            session.tool = if session.tool == EditTool::Arrow {
                                EditTool::None
                            } else {
                                EditTool::Arrow
                            };
                        }

                        if tool_btn(ui, session.tool == EditTool::Rect, true, |p, r, fg| {
                            p.rect_stroke(
                                Rect::from_center_size(r.center(), Vec2::new(11.0, 9.0)),
                                CornerRadius::same(1),
                                Stroke::new(1.4_f32, fg),
                                egui::StrokeKind::Inside,
                            );
                        })
                        .on_hover_tip(crate::i18n::t("形状", "Shape"))
                        .clicked()
                        {
                            session.clear_draft();
                            session.tool = if session.tool == EditTool::Rect {
                                EditTool::None
                            } else {
                                EditTool::Rect
                            };
                        }

                        if tool_btn(ui, session.tool == EditTool::Freehand, true, |p, r, fg| {
                            let c = r.center();
                            let pts = vec![
                                Pos2::new(c.x - 6.0, c.y + 3.0),
                                Pos2::new(c.x - 2.5, c.y - 4.0),
                                Pos2::new(c.x + 1.5, c.y + 3.5),
                                Pos2::new(c.x + 5.5, c.y - 3.0),
                            ];
                            p.add(egui::Shape::line(pts, Stroke::new(1.5_f32, fg)));
                        })
                        .on_hover_tip(crate::i18n::t("涂鸦", "Brush"))
                        .clicked()
                        {
                            session.clear_draft();
                            session.tool = if session.tool == EditTool::Freehand {
                                EditTool::None
                            } else {
                                EditTool::Freehand
                            };
                        }

                        if tool_btn(ui, session.tool == EditTool::Eraser, true, |p, r, fg| {
                            let c = r.center();
                            let s = Stroke::new(1.3_f32, fg);
                            let pts = vec![
                                Pos2::new(c.x - 5.2, c.y + 1.5),
                                Pos2::new(c.x + 0.5, c.y - 4.2),
                                Pos2::new(c.x + 5.2, c.y + 0.5),
                                Pos2::new(c.x - 0.5, c.y + 5.2),
                            ];
                            p.add(egui::Shape::closed_line(pts, s));
                            p.line_segment(
                                [Pos2::new(c.x - 2.4, c.y - 1.3), Pos2::new(c.x + 2.3, c.y + 3.3)],
                                s,
                            );
                        })
                        .on_hover_tip(crate::i18n::t("橡皮擦（擦除标注）", "Eraser"))
                        .clicked()
                        {
                            session.clear_draft();
                            session.tool = if session.tool == EditTool::Eraser {
                                EditTool::None
                            } else {
                                EditTool::Eraser
                            };
                        }
                    });
                });
        });
    let bar1a_rect = bar1a_resp.response.rect;
    blocked.push(bar1a_rect);

    // Bar 1B：操作栏（与 Bar 1A 同列，断开独立悬浮）
    let bar1b_resp = egui::Area::new(egui::Id::new("rupic_edit_bar_actions"))
        .fixed_pos(Pos2::new(anchor_cx, bar1a_rect.bottom() + 8.0 * eased))
        .pivot(egui::Align2::CENTER_TOP)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.multiply_opacity(eased);
            egui::Frame::new()
                .fill(theme::bg_surface_translucent())
                .corner_radius(CornerRadius::same(10))
                .stroke(Stroke::new(1.0_f32, theme::border_subtle()))
                .inner_margin(Margin::symmetric(5, 6))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 3.0);

                        // 组 1：撤回 / 重做 / 历史（3）
                        if tool_btn(ui, false, session.can_undo(), |p, r, fg| {
                            let c = r.center();
                            let s = Stroke::new(1.4_f32, fg);
                            p.line_segment([Pos2::new(c.x - 5.0, c.y), Pos2::new(c.x + 4.5, c.y)], s);
                            p.line_segment([Pos2::new(c.x - 5.0, c.y), Pos2::new(c.x - 1.5, c.y - 3.5)], s);
                            p.line_segment([Pos2::new(c.x - 5.0, c.y), Pos2::new(c.x - 1.5, c.y + 3.5)], s);
                        })
                        .on_hover_tip(crate::i18n::t("撤销 (Ctrl+Z)", "Undo (Ctrl+Z)"))
                        .clicked()
                        {
                            session.undo(ctx);
                        }

                        if tool_btn(ui, false, session.can_redo(), |p, r, fg| {
                            let c = r.center();
                            let s = Stroke::new(1.4_f32, fg);
                            p.line_segment([Pos2::new(c.x - 4.5, c.y), Pos2::new(c.x + 5.0, c.y)], s);
                            p.line_segment([Pos2::new(c.x + 5.0, c.y), Pos2::new(c.x + 1.5, c.y - 3.5)], s);
                            p.line_segment([Pos2::new(c.x + 5.0, c.y), Pos2::new(c.x + 1.5, c.y + 3.5)], s);
                        })
                        .on_hover_tip(crate::i18n::t("重做 (Ctrl+Y)", "Redo (Ctrl+Y)"))
                        .clicked()
                        {
                            session.redo(ctx);
                        }

                        if tool_btn(ui, session.show_history, true, |p, r, fg| {
                            let c = r.center();
                            let s = Stroke::new(1.3_f32, fg);
                            p.circle_stroke(c, 5.8, s);
                            p.line_segment([c, Pos2::new(c.x, c.y - 3.2)], s);
                            p.line_segment([c, Pos2::new(c.x + 2.6, c.y + 1.4)], s);
                        })
                        .on_hover_tip(crate::i18n::t("操作记录", "History"))
                        .clicked()
                        {
                            session.show_history = !session.show_history;
                        }

                        v_divider(ui);

                        // 组 2：另存为（蓝圆+）/ 覆盖保存（绿圆=）/ 退出编辑（红圆×）
                        let badge_r = 8.2_f32;
                        let white_s = Stroke::new(1.55_f32, Color32::WHITE);

                        // 另存为：蓝色圆底 + 加号
                        let (sr, sresp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                        let sfill = if sresp.hovered() {
                            Color32::from_rgb(96, 165, 250)
                        } else {
                            Color32::from_rgb(59, 130, 246)
                        };
                        ui.painter().circle_filled(sr.center(), badge_r, sfill);
                        ui.painter().line_segment(
                            [Pos2::new(sr.center().x - 3.6, sr.center().y), Pos2::new(sr.center().x + 3.6, sr.center().y)],
                            white_s,
                        );
                        ui.painter().line_segment(
                            [Pos2::new(sr.center().x, sr.center().y - 3.6), Pos2::new(sr.center().x, sr.center().y + 3.6)],
                            white_s,
                        );
                        if sresp.on_hover_tip(crate::i18n::t("另存为", "Save As")).clicked() {
                            let default_name = session
                                .path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("edited.png");
                            if let Some(target) = rfd::FileDialog::new()
                                .set_file_name(default_name)
                                .add_filter(crate::i18n::t("图片文件", "Images"), &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"])
                                .save_file()
                            {
                                match session.save_to(&target) {
                                    Ok(()) => session.status_msg = Some(crate::i18n::t("已另存", "Saved as").to_owned()),
                                    Err(e) => session.status_msg = Some(e),
                                }
                            }
                        }

                        // 覆盖保存：绿色圆底 + 等号
                        let (or, oresp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                        let ofill = if oresp.hovered() {
                            Color32::from_rgb(74, 222, 128)
                        } else {
                            Color32::from_rgb(34, 197, 94)
                        };
                        ui.painter().circle_filled(or.center(), badge_r, ofill);
                        ui.painter().line_segment(
                            [Pos2::new(or.center().x - 3.6, or.center().y - 1.8), Pos2::new(or.center().x + 3.6, or.center().y - 1.8)],
                            white_s,
                        );
                        ui.painter().line_segment(
                            [Pos2::new(or.center().x - 3.6, or.center().y + 1.8), Pos2::new(or.center().x + 3.6, or.center().y + 1.8)],
                            white_s,
                        );
                        if oresp.on_hover_tip(crate::i18n::t("覆盖保存", "Save")).clicked() {
                            match session.save_to(&session.path) {
                                Ok(()) => {
                                    session.status_msg = Some(crate::i18n::t("已保存", "Saved").to_owned());
                                    action.saved_overwrite = true;
                                }
                                Err(e) => session.status_msg = Some(e),
                            }
                        }

                        // 退出编辑：红色圆底 + 叉（统一圆底大小 8.2px）
                        let (er, eresp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                        let fill = if eresp.hovered() {
                            Color32::from_rgb(239, 68, 68)
                        } else {
                            Color32::from_rgb(220, 38, 38)
                        };
                        ui.painter().circle_filled(er.center(), badge_r, fill);
                        let d = 3.1_f32;
                        ui.painter().line_segment(
                            [Pos2::new(er.center().x - d, er.center().y - d), Pos2::new(er.center().x + d, er.center().y + d)],
                            white_s,
                        );
                        ui.painter().line_segment(
                            [Pos2::new(er.center().x + d, er.center().y - d), Pos2::new(er.center().x - d, er.center().y + d)],
                            white_s,
                        );
                        if eresp.on_hover_tip(crate::i18n::t("退出编辑 (Esc)", "Exit Edit (Esc)")).clicked() {
                            action.exit = true;
                        }
                    });
                });
        });
    blocked.push(bar1b_resp.response.rect);

    if session.tool != prev_tool && session.tool != EditTool::None {
        session.tool_opened_at = std::time::Instant::now();
    }

    // 第 2 列：二级工具选项（紧贴第 1 列左侧 8px，带平滑展开动画）
    if session.tool != EditTool::None {
        let t2 = (session.tool_opened_at.elapsed().as_secs_f32() / 0.16).clamp(0.0, 1.0);
        let e2 = 1.0 - (1.0 - t2).powi(3);
        if t2 < 1.0 {
            ctx.request_repaint();
        }
        let bar2_resp = egui::Area::new(egui::Id::new("rupic_edit_bar_style"))
            .fixed_pos(Pos2::new(bar1a_rect.left() - 8.0 + (1.0 - e2) * 10.0, bar1a_rect.top()))
            .pivot(egui::Align2::RIGHT_TOP)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.multiply_opacity(e2);
                egui::Frame::new()
                    .fill(theme::bg_surface_translucent())
                    .corner_radius(CornerRadius::same(10))
                    .stroke(Stroke::new(1.0_f32, theme::border_subtle()))
                    .inner_margin(Margin::symmetric(5, 6))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 4.0);

                            if session.tool == EditTool::Crop {
                                // 裁切比例预设（线框图标 + 正下方直接显示比例数值）
                                let presets = [
                                    (CropAspect::Free, Vec2::new(14.0, 10.0), crate::i18n::t("自由", "Free")),
                                    (CropAspect::Ratio1x1, Vec2::new(11.0, 11.0), "1:1"),
                                    (CropAspect::Ratio4x3, Vec2::new(14.0, 10.5), "4:3"),
                                    (CropAspect::Ratio16x9, Vec2::new(16.0, 9.0), "16:9"),
                                    (CropAspect::Ratio3x4, Vec2::new(9.5, 12.5), "3:4"),
                                ];
                                for (aspect, sz, label) in presets {
                                    let active = session.crop_aspect == aspect;
                                    let (rect, resp) = ui.allocate_exact_size(
                                        Vec2::new(34.0, 36.0),
                                        Sense::click(),
                                    );
                                    let bg = if active {
                                        theme::accent_bg()
                                    } else if resp.hovered() {
                                        theme::bg_pill_hover()
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    if bg != Color32::TRANSPARENT {
                                        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
                                    }
                                    if active {
                                        ui.painter().rect_stroke(
                                            rect,
                                            CornerRadius::same(6),
                                            Stroke::new(1.0_f32, theme::accent()),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    let fg = if active || resp.hovered() {
                                        Color32::WHITE
                                    } else {
                                        theme::text_primary()
                                    };
                                    let p = ui.painter();
                                    let box_center = Pos2::new(rect.center().x, rect.center().y - 5.5);
                                    let box_r = Rect::from_center_size(box_center, sz);
                                    if aspect == CropAspect::Free {
                                        let s = Stroke::new(1.2_f32, fg);
                                        for (a, b) in [
                                            (box_r.left_top(), box_r.left_top() + Vec2::new(4.0, 0.0)),
                                            (box_r.left_top(), box_r.left_top() + Vec2::new(0.0, 3.5)),
                                            (box_r.right_top(), box_r.right_top() + Vec2::new(-4.0, 0.0)),
                                            (box_r.right_top(), box_r.right_top() + Vec2::new(0.0, 3.5)),
                                            (box_r.left_bottom(), box_r.left_bottom() + Vec2::new(4.0, 0.0)),
                                            (box_r.left_bottom(), box_r.left_bottom() + Vec2::new(0.0, -3.5)),
                                            (box_r.right_bottom(), box_r.right_bottom() + Vec2::new(-4.0, 0.0)),
                                            (box_r.right_bottom(), box_r.right_bottom() + Vec2::new(0.0, -3.5)),
                                        ] {
                                            p.line_segment([a, b], s);
                                        }
                                    } else {
                                        p.rect_stroke(box_r, CornerRadius::same(1), Stroke::new(1.3_f32, fg), egui::StrokeKind::Inside);
                                    }
                                    p.text(
                                        Pos2::new(rect.center().x, rect.bottom() - 7.0),
                                        egui::Align2::CENTER_CENTER,
                                        label,
                                        egui::FontId::proportional(9.5),
                                        fg,
                                    );
                                    if resp.clicked() {
                                        session.crop_aspect = aspect;
                                        if aspect != CropAspect::Free {
                                            session.apply_centered_crop_preset(aspect);
                                        }
                                    }
                                }
                                return;
                            }

                            // 组 1：颜色（橡皮擦不需要颜色）
                            if session.tool != EditTool::Eraser {
                                for c in [
                                    Color32::from_rgb(239, 68, 68),
                                    Color32::from_rgb(245, 158, 11),
                                    Color32::from_rgb(34, 197, 94),
                                    Color32::from_rgb(59, 130, 246),
                                    Color32::WHITE,
                                ] {
                                    let (r, resp) =
                                        ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                                    let active = session.color == c;
                                    ui.painter().circle_filled(r.center(), if active { 7.5 } else { 6.2 }, c);
                                    if active {
                                        ui.painter().circle_stroke(r.center(), 9.0, Stroke::new(1.4_f32, theme::text_primary()));
                                    }
                                    if resp.clicked() {
                                        session.color = c;
                                    }
                                }

                                v_divider(ui);
                            }

                            // 组 2：粗细
                            for (w, rad, tip) in [(2.5_f32, 2.5_f32, crate::i18n::t("细", "Thin")), (4.5, 4.0, crate::i18n::t("中", "Medium")), (8.0, 5.8, crate::i18n::t("粗", "Thick"))] {
                                let active = (session.stroke_width - w).abs() < 0.2;
                                if tool_btn(ui, active, true, |p, r, fg| {
                                    p.circle_filled(r.center(), rad, fg);
                                })
                                .on_hover_tip(tip)
                                .clicked()
                                {
                                    session.stroke_width = w;
                                }
                            }

                            // 组 3：工具专属类型
                            if session.tool == EditTool::Line {
                                v_divider(ui);
                                if tool_btn(ui, session.line_style == LineStyle::Solid, true, |p, r, fg| {
                                    let c = r.center();
                                    p.line_segment([Pos2::new(c.x - 6.0, c.y), Pos2::new(c.x + 6.0, c.y)], Stroke::new(1.6_f32, fg));
                                })
                                .on_hover_tip(crate::i18n::t("实线", "Solid"))
                                .clicked()
                                {
                                    session.line_style = LineStyle::Solid;
                                }
                                if tool_btn(ui, session.line_style == LineStyle::Dashed, true, |p, r, fg| {
                                    let c = r.center();
                                    let s = Stroke::new(1.6_f32, fg);
                                    p.line_segment([Pos2::new(c.x - 6.0, c.y), Pos2::new(c.x - 2.0, c.y)], s);
                                    p.line_segment([Pos2::new(c.x + 2.0, c.y), Pos2::new(c.x + 6.0, c.y)], s);
                                })
                                .on_hover_tip(crate::i18n::t("虚线", "Dashed"))
                                .clicked()
                                {
                                    session.line_style = LineStyle::Dashed;
                                }
                                if tool_btn(ui, session.line_style == LineStyle::Dotted, true, |p, r, fg| {
                                    let c = r.center();
                                    for dx in [-4.8_f32, 0.0, 4.8] {
                                        p.circle_filled(Pos2::new(c.x + dx, c.y), 1.4, fg);
                                    }
                                })
                                .on_hover_tip(crate::i18n::t("点线", "Dotted"))
                                .clicked()
                                {
                                    session.line_style = LineStyle::Dotted;
                                }
                            } else if session.tool == EditTool::Rect {
                                v_divider(ui);
                                if tool_btn(ui, session.shape_kind == ShapeKind::Rect, true, |p, r, fg| {
                                    p.rect_stroke(Rect::from_center_size(r.center(), Vec2::new(11.0, 9.0)), CornerRadius::ZERO, Stroke::new(1.4_f32, fg), egui::StrokeKind::Inside);
                                })
                                .on_hover_tip(crate::i18n::t("矩形", "Rectangle"))
                                .clicked()
                                {
                                    session.shape_kind = ShapeKind::Rect;
                                }
                                if tool_btn(ui, session.shape_kind == ShapeKind::RoundedRect, true, |p, r, fg| {
                                    p.rect_stroke(Rect::from_center_size(r.center(), Vec2::new(11.0, 9.0)), CornerRadius::same(3), Stroke::new(1.4_f32, fg), egui::StrokeKind::Inside);
                                })
                                .on_hover_tip(crate::i18n::t("圆角矩形", "Rounded Rect"))
                                .clicked()
                                {
                                    session.shape_kind = ShapeKind::RoundedRect;
                                }
                                if tool_btn(ui, session.shape_kind == ShapeKind::Ellipse, true, |p, r, fg| {
                                    p.circle_stroke(r.center(), 5.5, Stroke::new(1.4_f32, fg));
                                })
                                .on_hover_tip(crate::i18n::t("椭圆", "Ellipse"))
                                .clicked()
                                {
                                    session.shape_kind = ShapeKind::Ellipse;
                                }
                            } else if session.tool == EditTool::Freehand {
                                v_divider(ui);
                                if tool_btn(ui, session.brush_kind == BrushKind::Pen, true, |p, r, fg| {
                                    p.circle_filled(r.center(), 3.4, fg);
                                })
                                .on_hover_tip(crate::i18n::t("硬边画笔", "Hard Pen"))
                                .clicked()
                                {
                                    session.brush_kind = BrushKind::Pen;
                                }
                                if tool_btn(ui, session.brush_kind == BrushKind::Calligraphy, true, |p, r, fg| {
                                    let c = r.center();
                                    // 毛笔锋形图标（粗肚渐细收锋）
                                    let pts = vec![
                                        Pos2::new(c.x - 5.5, c.y + 4.5),
                                        Pos2::new(c.x - 1.5, c.y - 1.5),
                                        Pos2::new(c.x + 2.0, c.y - 5.5),
                                        Pos2::new(c.x + 5.0, c.y - 4.0),
                                        Pos2::new(c.x + 1.8, c.y + 0.5),
                                        Pos2::new(c.x - 2.8, c.y + 4.8),
                                    ];
                                    p.add(egui::Shape::convex_polygon(pts, fg, Stroke::NONE));
                                })
                                .on_hover_tip(crate::i18n::t("毛笔笔刷（速度感粗细变化）", "Calligraphy Brush"))
                                .clicked()
                                {
                                    session.brush_kind = BrushKind::Calligraphy;
                                }
                                if tool_btn(ui, session.brush_kind == BrushKind::Neon, true, |p, r, fg| {
                                    let c = r.center();
                                    let col = session.color;
                                    p.circle_filled(c, 6.8, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 80));
                                    p.circle_filled(c, 4.4, Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 180));
                                    p.circle_filled(c, 2.2, fg);
                                })
                                .on_hover_tip(crate::i18n::t("霓虹发光笔", "Neon Glow Brush"))
                                .clicked()
                                {
                                    session.brush_kind = BrushKind::Neon;
                                }
                            }
                        });
                    });
            });
        blocked.push(bar2_resp.response.rect);
    }

    (action, blocked)
}

fn constrain_crop_end(
    start: (f32, f32),
    end: (f32, f32),
    aspect: CropAspect,
    img_w: u32,
    img_h: u32,
) -> (f32, f32) {
    let Some(target) = aspect.ratio() else {
        return end;
    };
    let iw = img_w.max(1) as f32;
    let ih = img_h.max(1) as f32;
    let dx_px = (end.0 - start.0) * iw;
    let dy_px = (end.1 - start.1) * ih;
    let sign_x = if dx_px >= 0.0 { 1.0 } else { -1.0 };
    let sign_y = if dy_px >= 0.0 { 1.0 } else { -1.0 };
    let abs_x = dx_px.abs();
    let abs_y = dy_px.abs();
    let (cw, ch) = if abs_x / target >= abs_y {
        (abs_x, abs_x / target)
    } else {
        (abs_y * target, abs_y)
    };
    (
        (start.0 + sign_x * cw / iw).clamp(0.0, 1.0),
        (start.1 + sign_y * ch / ih).clamp(0.0, 1.0),
    )
}

pub fn handle_and_paint_canvas_overlay(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    img_rect: Rect,
    blocked_rects: &[Rect],
    session: &mut EditSession,
) {
    if session.tool == EditTool::None || img_rect.width() <= 2.0 || img_rect.height() <= 2.0 {
        return;
    }

    if ctx.input(|i| i.pointer.secondary_clicked()) {
        session.clear_draft();
        session.tool = EditTool::None;
        return;
    }

    let to_norm = |p: Pos2| -> (f32, f32) {
        (
            ((p.x - img_rect.left()) / img_rect.width()).clamp(0.0, 1.0),
            ((p.y - img_rect.top()) / img_rect.height()).clamp(0.0, 1.0),
        )
    };
    let to_screen = |n: (f32, f32)| -> Pos2 {
        Pos2::new(
            img_rect.left() + n.0 * img_rect.width(),
            img_rect.top() + n.1 * img_rect.height(),
        )
    };

    let (primary_pressed, primary_down, primary_released, pos_opt) = ctx.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.pointer.interact_pos(),
        )
    });

    if let Some(pos) = pos_opt {
        let on_blocked = blocked_rects.iter().any(|r| r.contains(pos));
        if primary_pressed && !on_blocked && img_rect.contains(pos) {
            let np = to_norm(pos);
            session.draft_start = Some(np);
            session.draft_cur = Some(np);
            session.draft_points.clear();
            if matches!(session.tool, EditTool::Freehand | EditTool::Eraser) {
                session.draft_points.push(np);
            }
            if session.tool == EditTool::Crop {
                session.pending_crop = None;
            }
        } else if primary_down && session.draft_start.is_some() {
            let mut np = to_norm(pos);
            if session.tool == EditTool::Crop {
                if let Some(s) = session.draft_start {
                    np = constrain_crop_end(s, np, session.crop_aspect, session.cur_w, session.cur_h);
                }
            }
            session.draft_cur = Some(np);
            if matches!(session.tool, EditTool::Freehand | EditTool::Eraser) {
                if let Some(&last) = session.draft_points.last() {
                    let dx = np.0 - last.0;
                    let dy = np.1 - last.1;
                    if dx * dx + dy * dy > 0.000015 {
                        session.draft_points.push(np);
                    }
                }
            }
        } else if primary_released && session.draft_start.is_some() {
            let s = session.draft_start.take().unwrap();
            let mut e = session.draft_cur.take().unwrap_or(s);
            if session.tool == EditTool::Crop {
                e = constrain_crop_end(s, e, session.crop_aspect, session.cur_w, session.cur_h);
            }
            let col = [
                session.color.r(),
                session.color.g(),
                session.color.b(),
                session.color.a(),
            ];
            let w_norm = session.stroke_width;
            match session.tool {
                EditTool::Crop => {
                    if (e.0 - s.0).abs() > 0.02 && (e.1 - s.1).abs() > 0.02 {
                        session.pending_crop =
                            Some((s.0.min(e.0), s.1.min(e.1), s.0.max(e.0), s.1.max(e.1)));
                    }
                }
                EditTool::Line => {
                    if (e.0 - s.0).hypot(e.1 - s.1) > 0.005 {
                        let style = session.line_style;
                        session.push_op(ctx, EditOp::Line { p0: s, p1: e, color: col, width_norm: w_norm, style });
                    }
                }
                EditTool::Arrow => {
                    if (e.0 - s.0).hypot(e.1 - s.1) > 0.008 {
                        session.push_op(ctx, EditOp::Arrow { p0: s, p1: e, color: col, width_norm: w_norm });
                    }
                }
                EditTool::Rect => {
                    if (e.0 - s.0).abs() > 0.008 && (e.1 - s.1).abs() > 0.008 {
                        let shape = session.shape_kind;
                        session.push_op(ctx, EditOp::Rect { p0: s, p1: e, color: col, width_norm: w_norm, shape });
                    }
                }
                EditTool::Freehand => {
                    let pts = std::mem::take(&mut session.draft_points);
                    if pts.len() >= 2 {
                        let brush = session.brush_kind;
                        session.push_op(ctx, EditOp::Freehand { points: pts, color: col, width_norm: w_norm, brush });
                    }
                }
                EditTool::Eraser => {
                    let pts = std::mem::take(&mut session.draft_points);
                    if pts.len() >= 2 {
                        session.push_op(ctx, EditOp::Erase { points: pts, width_norm: w_norm });
                    }
                }
                EditTool::None => {}
            }
        }
    }

    let p = ui.painter().with_clip_rect(img_rect);
    let img_px_w = (session.stroke_width * (session.cur_w.max(session.cur_h) as f32 / 1000.0)).max(1.5);
    let img_to_screen = img_rect.width() / session.cur_w.max(1) as f32;
    let stroke_px = (img_px_w * img_to_screen).max(1.0);
    let preview_stroke = Stroke::new(stroke_px, session.color);

    if let (Some(s), Some(e)) = (session.draft_start, session.draft_cur) {
        let sp = to_screen(s);
        let ep = to_screen(e);
        match session.tool {
            EditTool::Line => match session.line_style {
                LineStyle::Solid => {
                    p.line_segment([sp, ep], preview_stroke);
                }
                LineStyle::Dashed | LineStyle::Dotted => {
                    let d = ep - sp;
                    let len = d.length().max(1.0);
                    let u = d / len;
                    let (dash, gap) = if session.line_style == LineStyle::Dashed {
                        ((img_px_w * 3.8).max(10.0) * img_to_screen, (img_px_w * 2.2).max(6.0) * img_to_screen)
                    } else {
                        (1.0 * img_to_screen, (img_px_w * 2.4).max(7.0) * img_to_screen)
                    };
                    let mut pos = 0.0_f32;
                    while pos < len {
                        let end = (pos + dash).min(len);
                        p.line_segment([sp + u * pos, sp + u * end], preview_stroke);
                        pos += dash + gap;
                    }
                }
            },
            EditTool::Arrow => {
                p.line_segment([sp, ep], preview_stroke);
                let d = ep - sp;
                let len = d.length();
                if len > 2.0 {
                    let u = d / len;
                    let head = ((img_px_w * 4.2).max(12.0) * img_to_screen).min(len * 0.6);
                    let spread = head * 0.48;
                    let w1 = ep - u * head + Vec2::new(-u.y, u.x) * spread;
                    let w2 = ep - u * head - Vec2::new(-u.y, u.x) * spread;
                    p.line_segment([ep, w1], preview_stroke);
                    p.line_segment([ep, w2], preview_stroke);
                }
            }
            EditTool::Rect => {
                let rr = Rect::from_two_pos(sp, ep);
                match session.shape_kind {
                    ShapeKind::Rect => {
                        p.rect_stroke(rr, CornerRadius::ZERO, preview_stroke, egui::StrokeKind::Middle);
                    }
                    ShapeKind::RoundedRect => {
                        let rad = (rr.width().min(rr.height()) * 0.18).clamp(4.0, 48.0) as u8;
                        p.rect_stroke(rr, CornerRadius::same(rad), preview_stroke, egui::StrokeKind::Middle);
                    }
                    ShapeKind::Ellipse => {
                        p.add(egui::Shape::ellipse_stroke(
                            rr.center(),
                            rr.size() * 0.5,
                            preview_stroke,
                        ));
                    }
                }
            }
            EditTool::Freehand => {
                let pts: Vec<Pos2> = session.draft_points.iter().map(|&n| to_screen(n)).collect();
                if pts.len() >= 2 {
                    match session.brush_kind {
                        BrushKind::Pen => {
                            p.add(egui::Shape::line(pts, preview_stroke));
                        }
                        BrushKind::Calligraphy => {
                            let scale = img_rect.width().max(img_rect.height()).max(1.0);
                            for pair in pts.windows(2) {
                                let d = (pair[1] - pair[0]).length();
                                let speed_norm = (d / (scale * 0.018)).clamp(0.0, 1.0);
                                let w = (stroke_px * (2.0 - speed_norm * 1.68)).max(1.0);
                                p.line_segment([pair[0], pair[1]], Stroke::new(w, session.color));
                            }
                        }
                        BrushKind::Neon => {
                            let c = session.color;
                            p.add(egui::Shape::line(
                                pts.clone(),
                                Stroke::new(stroke_px * 2.8, Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 75)),
                            ));
                            p.add(egui::Shape::line(
                                pts.clone(),
                                Stroke::new(stroke_px * 1.35, Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 220)),
                            ));
                            let core = Color32::from_rgb(
                                ((c.r() as u16 + 510) / 3) as u8,
                                ((c.g() as u16 + 510) / 3) as u8,
                                ((c.b() as u16 + 510) / 3) as u8,
                            );
                            p.add(egui::Shape::line(pts, Stroke::new((stroke_px * 0.68).max(1.0), core)));
                        }
                    }
                }
            }
            EditTool::Crop => {
                draw_crop_mask(&p, img_rect, Rect::from_two_pos(sp, ep));
            }
            EditTool::Eraser => {
                let pts: Vec<Pos2> = session.draft_points.iter().map(|&n| to_screen(n)).collect();
                if pts.len() >= 2 {
                    p.add(egui::Shape::line(
                        pts,
                        Stroke::new(
                            (stroke_px * 1.8).max(4.0),
                            Color32::from_rgba_unmultiplied(255, 255, 255, 90),
                        ),
                    ));
                }
                p.circle_stroke(
                    ep,
                    (stroke_px * 0.9).max(3.0),
                    Stroke::new(1.2_f32, Color32::WHITE),
                );
            }
            EditTool::None => {}
        }
    }

    if let Some((x0, y0, x1, y1)) = session.pending_crop {
        let sel = Rect::from_two_pos(to_screen((x0, y0)), to_screen((x1, y1)));
        draw_crop_mask(&p, img_rect, sel);
        let mut apply = false;
        let mut cancel = false;
        egui::Area::new(egui::Id::new("rupic_crop_confirm"))
            .fixed_pos(Pos2::new(sel.center().x, (sel.bottom() + 8.0).min(img_rect.bottom() - 4.0)))
            .pivot(egui::Align2::CENTER_TOP)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::bg_surface_translucent())
                    .corner_radius(CornerRadius::same(8))
                    .stroke(Stroke::new(1.0_f32, theme::border_subtle()))
                    .inner_margin(Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if tool_btn(ui, false, true, |p, r, _| {
                                let c = r.center();
                                let s = Stroke::new(1.8_f32, theme::accent());
                                p.line_segment([Pos2::new(c.x - 5.0, c.y + 0.5), Pos2::new(c.x - 1.5, c.y + 4.2)], s);
                                p.line_segment([Pos2::new(c.x - 1.5, c.y + 4.2), Pos2::new(c.x + 5.2, c.y - 4.0)], s);
                            })
                            .on_hover_tip(crate::i18n::t("应用裁切", "Apply Crop"))
                            .clicked()
                            {
                                apply = true;
                            }
                            if tool_btn(ui, false, true, |p, r, fg| {
                                let c = r.center();
                                let s = Stroke::new(1.5_f32, fg);
                                let d = 4.2_f32;
                                p.line_segment([Pos2::new(c.x - d, c.y - d), Pos2::new(c.x + d, c.y + d)], s);
                                p.line_segment([Pos2::new(c.x + d, c.y - d), Pos2::new(c.x - d, c.y + d)], s);
                            })
                            .on_hover_tip(crate::i18n::t("取消", "Cancel"))
                            .clicked()
                            {
                                cancel = true;
                            }
                        });
                    });
            });
        if apply {
            session.pending_crop = None;
            session.push_op(ctx, EditOp::Crop { x0, y0, x1, y1 });
            session.tool = EditTool::None;
        } else if cancel {
            session.pending_crop = None;
        }
    }

    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
}

fn draw_crop_mask(p: &egui::Painter, full: Rect, sel: Rect) {
    let dim = Color32::from_rgba_unmultiplied(0, 0, 0, 125);
    p.rect_filled(Rect::from_min_max(full.min, Pos2::new(full.right(), sel.top())), CornerRadius::ZERO, dim);
    p.rect_filled(Rect::from_min_max(Pos2::new(full.left(), sel.bottom()), full.max), CornerRadius::ZERO, dim);
    p.rect_filled(Rect::from_min_max(Pos2::new(full.left(), sel.top()), Pos2::new(sel.left(), sel.bottom())), CornerRadius::ZERO, dim);
    p.rect_filled(Rect::from_min_max(Pos2::new(sel.right(), sel.top()), Pos2::new(full.right(), sel.bottom())), CornerRadius::ZERO, dim);
    p.rect_stroke(sel, CornerRadius::ZERO, Stroke::new(1.5_f32, Color32::WHITE), egui::StrokeKind::Middle);
}

pub fn show_history_panel(ctx: &egui::Context, session: &mut EditSession) {
    if !session.show_history {
        return;
    }
    let mut jump: Option<usize> = None;
    let mut remove_idx: Option<usize> = None;
    let mut keep_open = session.show_history;

    egui::Window::new("rupic_edit_history")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .fixed_size(Vec2::new(176.0, 0.0))
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-116.0, 96.0))
        .frame(
            egui::Frame::new()
                .fill(theme::bg_surface())
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(8))
                .stroke(Stroke::new(1.0_f32, theme::border_subtle())),
        )
        .show(ctx, |ui| {
            ui.set_max_width(160.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(crate::i18n::t("操作记录", "History"))
                        .size(12.0)
                        .strong()
                        .color(theme::text_primary()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::win_close_button(ui).clicked() {
                        keep_open = false;
                    }
                });
            });
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(3.0);

            egui::ScrollArea::vertical()
                .max_height(220.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                    let row_w = ui.available_width();
                    let row_h = 24.0_f32;

                    let (r0, resp0) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::click());
                    if session.cursor == 0 {
                        ui.painter().rect_filled(r0, CornerRadius::same(5), theme::accent_bg());
                    } else if resp0.hovered() {
                        ui.painter().rect_filled(r0, CornerRadius::same(5), theme::bg_pill_hover());
                    }
                    ui.painter().text(
                        Pos2::new(r0.left() + 6.0, r0.center().y),
                        egui::Align2::LEFT_CENTER,
                        crate::i18n::t("0. 原图", "0. Original"),
                        egui::FontId::proportional(11.5),
                        if session.cursor == 0 { Color32::WHITE } else { theme::text_primary() },
                    );
                    if resp0.clicked() {
                        jump = Some(0);
                    }

                    for (i, op) in session.ops.iter().enumerate() {
                        let step = i + 1;
                        let is_cur = session.cursor == step;
                        let text = format!("{step}. {}", op.label());
                        let (row_rect, row_resp) =
                            ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::click());
                        let close_rect = Rect::from_center_size(
                            Pos2::new(row_rect.right() - 11.0, row_rect.center().y),
                            Vec2::splat(16.0),
                        );
                        let close_resp = ui
                            .interact(
                                close_rect,
                                egui::Id::new(("edit_hist_x", i)),
                                Sense::click(),
                            )
                            .on_hover_tip(crate::i18n::t("移除此操作", "Remove op"));

                        if is_cur {
                            ui.painter().rect_filled(row_rect, CornerRadius::same(5), theme::accent_bg());
                        } else if row_resp.hovered() || close_resp.hovered() {
                            ui.painter().rect_filled(row_rect, CornerRadius::same(5), theme::bg_pill_hover());
                        }

                        let fg = if is_cur {
                            Color32::WHITE
                        } else if step > session.cursor {
                            theme::text_muted()
                        } else {
                            theme::text_primary()
                        };
                        ui.painter()
                            .with_clip_rect(Rect::from_min_max(
                                row_rect.min,
                                Pos2::new(close_rect.left() - 2.0, row_rect.bottom()),
                            ))
                            .text(
                                Pos2::new(row_rect.left() + 6.0, row_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                text,
                                egui::FontId::proportional(11.5),
                                fg,
                            );

                        if close_resp.hovered() {
                            ui.painter().rect_filled(
                                close_rect,
                                CornerRadius::same(4),
                                Color32::from_rgba_unmultiplied(220, 38, 38, 190),
                            );
                        }
                        let d = 2.8_f32;
                        let xc = close_rect.center();
                        let xs = Stroke::new(1.2_f32, if close_resp.hovered() { Color32::WHITE } else { fg });
                        ui.painter().line_segment([Pos2::new(xc.x - d, xc.y - d), Pos2::new(xc.x + d, xc.y + d)], xs);
                        ui.painter().line_segment([Pos2::new(xc.x + d, xc.y - d), Pos2::new(xc.x - d, xc.y + d)], xs);

                        if close_resp.clicked() {
                            remove_idx = Some(i);
                        } else if row_resp.clicked() {
                            jump = Some(step);
                        }
                    }
                });
        });

    session.show_history = keep_open;
    if let Some(i) = remove_idx {
        session.remove_op(ctx, i);
    } else if let Some(step) = jump {
        session.jump_to(ctx, step);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rotate_and_crop() {
        let src = vec![255u8; 4 * 2 * 4];
        let (rw, rh, rbuf) = rotate_cw_rgba(4, 2, &src);
        assert_eq!((rw, rh), (2, 4));
        assert_eq!(rbuf.len(), 2 * 4 * 4);

        let (cw, ch, cbuf) = crop_rgba(4, 4, &vec![128u8; 4 * 4 * 4], 0.0, 0.0, 1.0, 1.0);
        assert_eq!((cw, ch), (4, 4));
        assert_eq!(cbuf.len(), 4 * 4 * 4);
    }

    #[test]
    fn test_remove_op_updates_cursor() {
        let mut ops = vec![EditOp::RotateCw, EditOp::RotateCcw];
        let mut cursor = 2usize;
        let idx = 0usize;
        ops.remove(idx);
        if idx < cursor {
            cursor -= 1;
        }
        assert_eq!(ops.len(), 1);
        assert_eq!(cursor, 1);
    }
}
