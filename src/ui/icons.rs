use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};

use crate::config::GalleryLayout;
use crate::ui::theme;

const BTN_SIZE: Vec2 = Vec2::new(28.0, 28.0);

fn icon_frame(ui: &mut egui::Ui, active: bool) -> (Rect, egui::Response, Color32) {
    let (rect, resp) = ui.allocate_exact_size(BTN_SIZE, Sense::click());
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
    let fg = if active {
        Color32::WHITE
    } else if resp.hovered() {
        Color32::WHITE
    } else {
        theme::text_primary()
    };
    (rect, resp, fg)
}

/// 绘制 RuPic 矢量 Logo：黑底圆角矩形 + 白色字母 P + 右下橘点（形似 P/R）
pub fn paint_rupic_logo(p: &egui::Painter, rect: Rect) {
    let s = rect.width().min(rect.height());
    let bg = Color32::from_rgb(18, 18, 22);
    let orange = Color32::from_rgb(255, 122, 24);
    let r = (s * 0.24).round().clamp(4.0, 255.0) as u8;

    p.rect_filled(rect, CornerRadius::same(r), bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(r),
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 32)),
        egui::StrokeKind::Inside,
    );

    let c = rect.center();
    // 竖干
    let stem = Rect::from_min_max(
        Pos2::new(c.x - 0.26 * s, c.y - 0.29 * s),
        Pos2::new(c.x - 0.12 * s, c.y + 0.29 * s),
    );
    // 上半圆肚外轮廓
    let bowl = Rect::from_min_max(
        Pos2::new(c.x - 0.26 * s, c.y - 0.29 * s),
        Pos2::new(c.x + 0.25 * s, c.y + 0.04 * s),
    );
    let outer_cr = (0.165 * s).round().clamp(2.0, 255.0) as u8;
    let stem_cr = (0.03 * s).round().clamp(1.0, 255.0) as u8;
    p.rect_filled(
        bowl,
        CornerRadius {
            nw: stem_cr,
            sw: stem_cr,
            ne: outer_cr,
            se: outer_cr,
        },
        Color32::WHITE,
    );
    p.rect_filled(stem, CornerRadius::same(stem_cr), Color32::WHITE);

    // 上半圆肚内镂空
    let hole = Rect::from_min_max(
        Pos2::new(c.x - 0.12 * s, c.y - 0.165 * s),
        Pos2::new(c.x + 0.11 * s, c.y - 0.085 * s),
    );
    let hole_cr = (0.04 * s).round().clamp(1.0, 255.0) as u8;
    p.rect_filled(
        hole,
        CornerRadius {
            nw: 0,
            sw: 0,
            ne: hole_cr,
            se: hole_cr,
        },
        bg,
    );

    // 右下橘点（与竖干底边对齐，构成 P / R 双意象）
    p.circle_filled(Pos2::new(c.x + 0.155 * s, c.y + 0.19 * s), 0.10 * s, orange);
}

/// 生成 64×64 RGBA 窗口/任务栏图标（4×4 超采样抗锯齿）
pub fn build_window_icon() -> egui::IconData {
    let size = 64u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];

    let in_round_rect = |px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, rl: f32, rr: f32| {
        if px < x0 || px > x1 || py < y0 || py > y1 {
            return false;
        }
        let r = if px < (x0 + x1) * 0.5 { rl } else { rr };
        if r <= 0.0 {
            return true;
        }
        let cx = if px < x0 + r {
            x0 + r
        } else if px > x1 - r {
            x1 - r
        } else {
            return true;
        };
        let cy = if py < y0 + r {
            y0 + r
        } else if py > y1 - r {
            y1 - r
        } else {
            return true;
        };
        let dx = px - cx;
        let dy = py - cy;
        dx * dx + dy * dy <= r * r
    };

    for y in 0..size {
        for x in 0..size {
            let mut acc = [0.0f32; 4];
            for sy in 0..4 {
                for sx in 0..4 {
                    let u = (x as f32 + (sx as f32 + 0.5) * 0.25) / size as f32;
                    let v = (y as f32 + (sy as f32 + 0.5) * 0.25) / size as f32;
                    let bg_in = in_round_rect(u, v, 0.02, 0.02, 0.98, 0.98, 0.23, 0.23);
                    if !bg_in {
                        continue;
                    }
                    let lx = u - 0.5;
                    let ly = v - 0.5;
                    let stem = in_round_rect(lx, ly, -0.26, -0.29, -0.12, 0.29, 0.03, 0.03);
                    let bowl = in_round_rect(lx, ly, -0.26, -0.29, 0.25, 0.04, 0.03, 0.165);
                    let hole = in_round_rect(lx, ly, -0.12, -0.165, 0.11, -0.085, 0.0, 0.04);
                    let dx = lx - 0.155;
                    let dy = ly - 0.19;
                    let dot = dx * dx + dy * dy <= 0.10 * 0.10;

                    let (r, g, b) = if dot {
                        (255.0, 122.0, 24.0)
                    } else if (stem || bowl) && !hole {
                        (255.0, 255.0, 255.0)
                    } else {
                        (18.0, 18.0, 22.0)
                    };
                    acc[0] += r;
                    acc[1] += g;
                    acc[2] += b;
                    acc[3] += 255.0;
                }
            }
            let idx = ((y * size + x) * 4) as usize;
            let n = 16.0;
            rgba[idx] = (acc[0] / n).round() as u8;
            rgba[idx + 1] = (acc[1] / n).round() as u8;
            rgba[idx + 2] = (acc[2] / n).round() as u8;
            rgba[idx + 3] = (acc[3] / n).round() as u8;
        }
    }

    egui::IconData {
        rgba,
        width: size,
        height: size,
    }
}

/// 在图片卡片右上角绘制空心云朵角标，提示该图片位于云端
pub fn paint_cloud_badge(p: &egui::Painter, top_right: Pos2) {
    let center = Pos2::new(top_right.x - 14.0, top_right.y + 13.0);
    let bg = Color32::from_rgba_unmultiplied(12, 14, 18, 185);
    p.circle_filled(center, 9.5, bg);
    let s = Stroke::new(1.25_f32, Color32::WHITE);
    p.circle_stroke(Pos2::new(center.x - 2.6, center.y + 0.6), 2.3, s);
    p.circle_stroke(Pos2::new(center.x + 0.1, center.y - 1.2), 2.7, s);
    p.circle_stroke(Pos2::new(center.x + 3.0, center.y + 0.8), 2.0, s);
    p.rect_filled(
        Rect::from_min_max(
            Pos2::new(center.x - 3.0, center.y + 0.1),
            Pos2::new(center.x + 3.3, center.y + 3.0),
        ),
        CornerRadius::ZERO,
        bg,
    );
    p.line_segment(
        [
            Pos2::new(center.x - 3.2, center.y + 3.0),
            Pos2::new(center.x + 3.4, center.y + 3.0),
        ],
        s,
    );
}

/// 矢量「视图切换」下拉按钮：[日历 时间线 ▾] / [叠放文件夹 文件夹 ▾]
pub fn view_mode_selector_button(ui: &mut egui::Ui, is_timeline: bool) -> egui::Response {
    let label = if is_timeline {
        crate::i18n::tr(crate::i18n::Tr::Timeline)
    } else {
        crate::i18n::tr(crate::i18n::Tr::Folders)
    };
    let font_id = egui::FontId::proportional(11.5);
    let text_w = ui.fonts(|f| {
        f.layout_no_wrap(label.to_owned(), font_id.clone(), Color32::WHITE)
            .size()
            .x
    });
    let btn_w = (26.0 + text_w + 22.0).max(80.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(btn_w, 26.0), Sense::click());
    let bg = if resp.hovered() {
        theme::bg_pill_hover()
    } else {
        theme::bg_pill()
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    let fg = if resp.hovered() {
        Color32::WHITE
    } else {
        theme::text_primary()
    };
    let p = ui.painter();
    let ic = Pos2::new(rect.left() + 14.0, rect.center().y);
    if is_timeline {
        let r = Rect::from_center_size(ic, Vec2::new(12.0, 11.0));
        p.rect_stroke(
            r,
            CornerRadius::same(2),
            Stroke::new(1.25_f32, fg),
            egui::StrokeKind::Inside,
        );
        p.line_segment(
            [
                Pos2::new(r.left() + 1.0, r.top() + 3.6),
                Pos2::new(r.right() - 1.0, r.top() + 3.6),
            ],
            Stroke::new(1.2_f32, fg),
        );
        p.line_segment(
            [
                Pos2::new(ic.x - 3.0, r.top() - 1.5),
                Pos2::new(ic.x - 3.0, r.top() + 1.5),
            ],
            Stroke::new(1.2_f32, fg),
        );
        p.line_segment(
            [
                Pos2::new(ic.x + 3.0, r.top() - 1.5),
                Pos2::new(ic.x + 3.0, r.top() + 1.5),
            ],
            Stroke::new(1.2_f32, fg),
        );
    } else {
        let s = Stroke::new(1.2_f32, fg);
        let back = vec![
            Pos2::new(ic.x - 4.0, ic.y - 5.2),
            Pos2::new(ic.x - 0.8, ic.y - 5.2),
            Pos2::new(ic.x + 0.4, ic.y - 3.8),
            Pos2::new(ic.x + 6.2, ic.y - 3.8),
            Pos2::new(ic.x + 6.2, ic.y + 2.4),
            Pos2::new(ic.x - 4.0, ic.y + 2.4),
        ];
        p.add(egui::Shape::closed_line(back, s));
        let front = vec![
            Pos2::new(ic.x - 6.2, ic.y - 2.6),
            Pos2::new(ic.x - 2.8, ic.y - 2.6),
            Pos2::new(ic.x - 1.6, ic.y - 1.2),
            Pos2::new(ic.x + 4.0, ic.y - 1.2),
            Pos2::new(ic.x + 4.0, ic.y + 4.8),
            Pos2::new(ic.x - 6.2, ic.y + 4.8),
        ];
        p.add(egui::Shape::convex_polygon(front.clone(), bg, Stroke::NONE));
        p.add(egui::Shape::closed_line(front, s));
    }
    p.text(
        Pos2::new(rect.left() + 26.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font_id,
        fg,
    );
    let tx = rect.right() - 10.0;
    let ty = rect.center().y;
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(tx - 3.0, ty - 1.5),
            Pos2::new(tx + 3.0, ty - 1.5),
            Pos2::new(tx, ty + 2.0),
        ],
        fg,
        Stroke::NONE,
    ));
    resp
}

/// 矢量「刷新」图标按钮（顺时针圆弧 + 实心三角箭头）
#[allow(dead_code)]
pub fn refresh_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), theme::bg_pill_hover());
    }
    let fg = if resp.hovered() {
        Color32::WHITE
    } else {
        theme::text_primary()
    };
    let p = ui.painter();
    let c = rect.center();
    let r = 6.0_f32;
    let s = Stroke::new(1.4_f32, fg);
    // 圆弧开口位于右上角
    let start = 0.45_f32;
    let end = std::f32::consts::TAU - 0.55_f32;
    let segs = 20;
    let mut arc = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let a = start + (end - start) * (i as f32 / segs as f32);
        arc.push(Pos2::new(c.x + a.cos() * r, c.y + a.sin() * r));
    }
    p.add(egui::Shape::line(arc, s));
    // 末端顺时针实心三角箭头
    let tip_angle = end + 0.12;
    let tip = Pos2::new(c.x + tip_angle.cos() * r, c.y + tip_angle.sin() * r);
    let tx = -tip_angle.sin();
    let ty = tip_angle.cos();
    let nx = tip_angle.cos();
    let ny = tip_angle.sin();
    let arrow = vec![
        Pos2::new(tip.x + tx * 2.8, tip.y + ty * 2.8),
        Pos2::new(tip.x - tx * 2.2 + nx * 3.0, tip.y - ty * 2.2 + ny * 3.0),
        Pos2::new(tip.x - tx * 2.2 - nx * 3.0, tip.y - ty * 2.2 - ny * 3.0),
    ];
    p.add(egui::Shape::convex_polygon(arrow, fg, Stroke::NONE));
    resp
}

/// 矢量「三个竖点（更多/设置）」图标按钮
pub fn more_menu_button(ui: &mut egui::Ui, active: bool) -> egui::Response {
    let (rect, resp, fg) = icon_frame(ui, active);
    let c = rect.center();
    let p = ui.painter();
    for dy in [-4.5_f32, 0.0, 4.5] {
        p.circle_filled(Pos2::new(c.x, c.y + dy), 1.35, fg);
    }
    resp
}

/// 矢量「侧栏开关」图标按钮（矩形内带竖向分隔线，匹配示例图）
pub fn sidebar_toggle_button(ui: &mut egui::Ui, active: bool) -> egui::Response {
    let (rect, resp, fg) = icon_frame(ui, active);
    let r = Rect::from_center_size(rect.center(), Vec2::new(15.0, 12.0));
    let p = ui.painter();
    p.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.3_f32, fg), egui::StrokeKind::Inside);
    let div_x = r.right() - 4.5;
    p.line_segment(
        [Pos2::new(div_x, r.top() + 1.0), Pos2::new(div_x, r.bottom() - 1.0)],
        Stroke::new(1.2_f32, fg),
    );
    resp
}

/// 矢量「布局选择」下拉按钮：[布局图标] 布局 ▾
pub fn layout_selector_button(ui: &mut egui::Ui, layout: GalleryLayout) -> egui::Response {
    let label = crate::i18n::tr(crate::i18n::Tr::Layout);
    let font_id = egui::FontId::proportional(11.5);
    let text_w = ui.fonts(|f| {
        f.layout_no_wrap(label.to_owned(), font_id.clone(), Color32::WHITE)
            .size()
            .x
    });
    let btn_w = (26.0 + text_w + 22.0).max(72.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(btn_w, 26.0), Sense::click());
    let bg = if resp.hovered() {
        theme::bg_pill_hover()
    } else {
        theme::bg_pill()
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    let fg = if resp.hovered() {
        Color32::WHITE
    } else {
        theme::text_primary()
    };
    let p = ui.painter();
    let ic = Pos2::new(rect.left() + 14.0, rect.center().y);
    match layout {
        GalleryLayout::Grid => {
            let sz = Vec2::splat(4.6);
            let off = 3.3_f32;
            for (dx, dy) in [(-off, -off), (off, -off), (-off, off), (off, off)] {
                p.rect_filled(
                    Rect::from_center_size(Pos2::new(ic.x + dx, ic.y + dy), sz),
                    CornerRadius::same(1),
                    fg,
                );
            }
        }
        GalleryLayout::Masonry => {
            p.rect_filled(
                Rect::from_min_size(Pos2::new(ic.x - 5.5, ic.y - 5.5), Vec2::new(3.0, 6.5)),
                CornerRadius::same(1),
                fg,
            );
            p.rect_filled(
                Rect::from_min_size(Pos2::new(ic.x - 1.5, ic.y - 5.5), Vec2::new(3.0, 11.0)),
                CornerRadius::same(1),
                fg,
            );
            p.rect_filled(
                Rect::from_min_size(Pos2::new(ic.x + 2.5, ic.y - 5.5), Vec2::new(3.0, 8.0)),
                CornerRadius::same(1),
                fg,
            );
        }
    }
    p.text(
        Pos2::new(rect.left() + 26.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font_id,
        fg,
    );
    let tx = rect.right() - 10.0;
    let ty = rect.center().y;
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(tx - 3.0, ty - 1.5),
            Pos2::new(tx + 3.0, ty - 1.5),
            Pos2::new(tx, ty + 2.0),
        ],
        fg,
        Stroke::NONE,
    ));
    resp
}

/// 矢量「排序选择」下拉按钮：[⇅] 排序 ▾
pub fn sort_selector_button(ui: &mut egui::Ui) -> egui::Response {
    let label = crate::i18n::tr(crate::i18n::Tr::Sort);
    let font_id = egui::FontId::proportional(11.5);
    let text_w = ui.fonts(|f| {
        f.layout_no_wrap(label.to_owned(), font_id.clone(), Color32::WHITE)
            .size()
            .x
    });
    let btn_w = (26.0 + text_w + 22.0).max(72.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(btn_w, 26.0), Sense::click());
    let bg = if resp.hovered() {
        theme::bg_pill_hover()
    } else {
        theme::bg_pill()
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    let fg = if resp.hovered() {
        Color32::WHITE
    } else {
        theme::text_primary()
    };
    let p = ui.painter();
    let ic = Pos2::new(rect.left() + 14.0, rect.center().y);
    let s = Stroke::new(1.3_f32, fg);
    // 左上箭头 ↑
    let lx = ic.x - 2.8;
    p.line_segment([Pos2::new(lx, ic.y + 4.5), Pos2::new(lx, ic.y - 4.5)], s);
    p.line_segment([Pos2::new(lx - 2.6, ic.y - 2.0), Pos2::new(lx, ic.y - 4.5)], s);
    p.line_segment([Pos2::new(lx + 2.6, ic.y - 2.0), Pos2::new(lx, ic.y - 4.5)], s);
    // 右下箭头 ↓
    let rx = ic.x + 2.8;
    p.line_segment([Pos2::new(rx, ic.y - 4.5), Pos2::new(rx, ic.y + 4.5)], s);
    p.line_segment([Pos2::new(rx - 2.6, ic.y + 2.0), Pos2::new(rx, ic.y + 4.5)], s);
    p.line_segment([Pos2::new(rx + 2.6, ic.y + 2.0), Pos2::new(rx, ic.y + 4.5)], s);

    p.text(
        Pos2::new(rect.left() + 26.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        font_id,
        fg,
    );
    let tx = rect.right() - 10.0;
    let ty = rect.center().y;
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(tx - 3.0, ty - 1.5),
            Pos2::new(tx + 3.0, ty - 1.5),
            Pos2::new(tx, ty + 2.0),
        ],
        fg,
        Stroke::NONE,
    ));
    resp
}

/// 搜索范围下拉小三角（纯矢量，避免字体缺字变成空心方块）
pub fn search_scope_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::click());
    let bg = if resp.hovered() {
        theme::bg_pill_hover()
    } else {
        theme::bg_pill()
    };
    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0_f32, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    let fg = if resp.hovered() {
        Color32::WHITE
    } else {
        theme::text_primary()
    };
    let c = rect.center();
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(c.x - 3.5, c.y - 1.6),
            Pos2::new(c.x + 3.5, c.y - 1.6),
            Pos2::new(c.x, c.y + 2.4),
        ],
        fg,
        Stroke::NONE,
    ));
    resp
}

/// 绘制文件夹树条目图标：网络位置=云朵，含支持图片=实心白文件夹，空/无支持图片=白边空心文件夹
pub fn paint_folder_icon(
    p: &egui::Painter,
    c: Pos2,
    has_images: bool,
    is_network: bool,
    color: Color32,
) {
    if is_network {
        // 简洁云朵轮廓
        let s = Stroke::new(1.25_f32, color);
        p.circle_stroke(Pos2::new(c.x - 3.4, c.y + 0.8), 2.8, s);
        p.circle_stroke(Pos2::new(c.x, c.y - 1.4), 3.3, s);
        p.circle_stroke(Pos2::new(c.x + 3.6, c.y + 1.0), 2.5, s);
        p.rect_filled(
            Rect::from_min_max(Pos2::new(c.x - 4.0, c.y + 0.2), Pos2::new(c.x + 4.0, c.y + 3.6)),
            CornerRadius::ZERO,
            theme::bg_surface(),
        );
        p.line_segment(
            [Pos2::new(c.x - 4.2, c.y + 3.6), Pos2::new(c.x + 4.2, c.y + 3.6)],
            s,
        );
        return;
    }

    let pts = vec![
        Pos2::new(c.x - 6.0, c.y - 4.2),
        Pos2::new(c.x - 1.6, c.y - 4.2),
        Pos2::new(c.x - 0.3, c.y - 2.6),
        Pos2::new(c.x + 6.0, c.y - 2.6),
        Pos2::new(c.x + 6.0, c.y + 4.6),
        Pos2::new(c.x - 6.0, c.y + 4.6),
    ];
    if has_images {
        p.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
    } else {
        p.add(egui::Shape::closed_line(pts, Stroke::new(1.25_f32, color)));
    }
}

/// 矢量「编辑（铅笔）」图标按钮
pub fn edit_button(ui: &mut egui::Ui, active: bool) -> egui::Response {
    let (rect, resp, fg) = icon_frame(ui, active);
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new("rupic_edit_btn_rect"), rect));
    let c = rect.center();
    let p = ui.painter();
    let s = Stroke::new(1.4_f32, fg);
    // 斜向铅笔主体
    let body = vec![
        Pos2::new(c.x - 5.5, c.y + 2.5),
        Pos2::new(c.x + 2.5, c.y - 5.5),
        Pos2::new(c.x + 5.5, c.y - 2.5),
        Pos2::new(c.x - 2.5, c.y + 5.5),
    ];
    p.add(egui::Shape::closed_line(body, s));
    // 笔尖
    p.line_segment(
        [Pos2::new(c.x - 5.5, c.y + 2.5), Pos2::new(c.x - 6.5, c.y + 6.5)],
        s,
    );
    p.line_segment(
        [Pos2::new(c.x - 2.5, c.y + 5.5), Pos2::new(c.x - 6.5, c.y + 6.5)],
        s,
    );
    resp
}

/// 矢量「圆形感叹号」信息图标按钮
pub fn info_button(ui: &mut egui::Ui, active: bool) -> egui::Response {
    let (rect, resp, fg) = icon_frame(ui, active);
    let c = rect.center();
    let p = ui.painter();
    p.circle_stroke(c, 7.2, Stroke::new(1.4_f32, fg));
    // 感叹号竖线
    p.line_segment(
        [Pos2::new(c.x, c.y - 3.6), Pos2::new(c.x, c.y + 1.2)],
        Stroke::new(1.6_f32, fg),
    );
    // 感叹号圆点
    p.circle_filled(Pos2::new(c.x, c.y + 3.8), 1.0, fg);
    resp
}

/// 矢量「图钉」置顶图标按钮，带平滑旋转与按压弹跳动画
pub fn pin_button(ui: &mut egui::Ui, ctx: &egui::Context, pinned: bool) -> egui::Response {
    let (rect, resp, fg) = icon_frame(ui, pinned);
    let t = ctx.animate_value_with_time(
        egui::Id::new("rupic_pin_anim"),
        if pinned { 1.0_f32 } else { 0.0_f32 },
        0.22,
    );

    // 动画：未置顶时倾斜约 36°，置顶时旋转至竖直 0° 并微微下压
    let angle = (1.0 - t) * 0.62_f32;
    let y_shift = t * 1.4_f32;
    let bounce = (t * std::f32::consts::PI).sin() * 1.5_f32;
    let c = Pos2::new(rect.center().x, rect.center().y + y_shift - bounce * 0.5);
    let (cos_a, sin_a) = (angle.cos(), angle.sin());
    let rot = |dx: f32, dy: f32| -> Pos2 {
        Pos2::new(c.x + dx * cos_a - dy * sin_a, c.y + dx * sin_a + dy * cos_a)
    };

    let p = ui.painter();
    let pin_color = if pinned { Color32::WHITE } else { fg };
    let s = Stroke::new(1.4_f32, pin_color);

    // 图钉头部横杠
    p.line_segment([rot(-3.6, -6.2), rot(3.6, -6.2)], Stroke::new(1.6_f32, pin_color));
    // 图钉躯干梯形
    let body = vec![
        rot(-2.5, -6.0),
        rot(2.5, -6.0),
        rot(2.0, -1.2),
        rot(4.2, 1.4),
        rot(-4.2, 1.4),
        rot(-2.0, -1.2),
    ];
    if pinned {
        p.add(egui::Shape::convex_polygon(body.clone(), pin_color, Stroke::NONE));
    } else {
        p.add(egui::Shape::closed_line(body, s));
    }
    // 针尖
    p.line_segment([rot(0.0, 1.4), rot(0.0, 6.8)], Stroke::new(1.5_f32, pin_color));

    resp
}

/// 矢量窗体最小化/最大化/关闭按钮
pub fn win_min_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp, fg) = icon_frame(ui, false);
    let c = rect.center();
    ui.painter().line_segment(
        [Pos2::new(c.x - 5.0, c.y + 0.5), Pos2::new(c.x + 5.0, c.y + 0.5)],
        Stroke::new(1.3_f32, fg),
    );
    resp
}

pub fn win_max_button(ui: &mut egui::Ui, maximized: bool) -> egui::Response {
    let (rect, resp, fg) = icon_frame(ui, false);
    let p = ui.painter();
    let s = Stroke::new(1.3_f32, fg);
    if maximized {
        let c = rect.center();
        let front = Rect::from_min_size(Pos2::new(c.x - 4.8, c.y - 2.6), Vec2::splat(7.4));
        p.rect_stroke(front, CornerRadius::same(1), s, egui::StrokeKind::Inside);
        let back_top_y = front.top() - 2.2;
        let back_right_x = front.right() + 2.2;
        p.line_segment(
            [Pos2::new(front.left() + 2.0, back_top_y), Pos2::new(back_right_x, back_top_y)],
            s,
        );
        p.line_segment(
            [Pos2::new(back_right_x, back_top_y), Pos2::new(back_right_x, front.bottom() - 2.0)],
            s,
        );
    } else {
        let r = Rect::from_center_size(rect.center(), Vec2::splat(9.0));
        p.rect_stroke(r, CornerRadius::same(1), s, egui::StrokeKind::Inside);
    }
    resp
}

pub fn win_close_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(BTN_SIZE, Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), Color32::from_rgb(196, 43, 28));
    }
    let fg = if resp.hovered() {
        Color32::WHITE
    } else {
        theme::text_primary()
    };
    let c = rect.center();
    let d = 4.6_f32;
    let s = Stroke::new(1.4_f32, fg);
    ui.painter().line_segment([Pos2::new(c.x - d, c.y - d), Pos2::new(c.x + d, c.y + d)], s);
    ui.painter().line_segment([Pos2::new(c.x + d, c.y - d), Pos2::new(c.x - d, c.y + d)], s);
    resp
}

fn star_points(center: Pos2, outer_r: f32, inner_r: f32) -> Vec<Pos2> {
    let mut pts = Vec::with_capacity(10);
    for i in 0..10 {
        let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let r = if i % 2 == 0 { outer_r } else { inner_r };
        pts.push(Pos2::new(center.x + r * angle.cos(), center.y + r * angle.sin()));
    }
    pts
}

/// 缩略图左上角金色星标收藏徽章
pub fn paint_star_badge(painter: &egui::Painter, top_left: Pos2) {
    let center = top_left + Vec2::new(13.0, 13.0);
    painter.circle_filled(center, 9.0, Color32::from_rgba_unmultiplied(12, 14, 20, 185));
    let pts = star_points(center, 5.8, 2.5);
    painter.add(egui::Shape::convex_polygon(
        pts,
        Color32::from_rgb(250, 204, 21),
        Stroke::NONE,
    ));
}

/// 工具栏「仅看收藏」星标筛选按钮
pub fn star_filter_button(ui: &mut egui::Ui, active: bool) -> egui::Response {
    let (rect, resp, fg) = icon_frame(ui, active);
    let center = rect.center();
    let pts = star_points(center, 6.4, 2.8);
    if active {
        ui.painter().add(egui::Shape::convex_polygon(
            pts,
            Color32::from_rgb(250, 204, 21),
            Stroke::NONE,
        ));
    } else {
        ui.painter()
            .add(egui::Shape::closed_line(pts, Stroke::new(1.3_f32, fg)));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
