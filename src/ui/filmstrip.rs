use std::collections::HashMap;
use std::path::PathBuf;

use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, Vec2};

use crate::cache::ImageCache;
use crate::i18n::{self, Tr};
use crate::ui::theme::{self, HoverTipExt};

/// 缩略图通览栏吸附位置（支持看图框上/下/左/右四边，在设置面板中修改）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockSide {
    Top,
    Bottom,
    Left,
    Right,
}

impl DockSide {
    pub fn is_horizontal(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Top => i18n::tr(Tr::DockTop),
            Self::Bottom => i18n::tr(Tr::DockBottom),
            Self::Left => i18n::tr(Tr::DockLeft),
            Self::Right => i18n::tr(Tr::DockRight),
        }
    }
}

pub struct FilmstripAction {
    pub select_index: Option<usize>,
    pub open_settings: bool,
    pub drag_out_path: Option<PathBuf>,
}

/// 计算居中裁剪（aspect-fill）的 UV 矩形，让缩略图无黑边、不变形地撑满容器
fn cover_uv(tex_size: Vec2, slot_size: Vec2) -> Rect {
    if tex_size.x <= 0.0 || tex_size.y <= 0.0 || slot_size.x <= 0.0 || slot_size.y <= 0.0 {
        return Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    }
    let tex_aspect = tex_size.x / tex_size.y;
    let slot_aspect = slot_size.x / slot_size.y;
    if tex_aspect > slot_aspect {
        let frac = slot_aspect / tex_aspect;
        let pad = (1.0 - frac) * 0.5;
        Rect::from_min_max(egui::pos2(pad, 0.0), egui::pos2(1.0 - pad, 1.0))
    } else {
        let frac = tex_aspect / slot_aspect;
        let pad = (1.0 - frac) * 0.5;
        Rect::from_min_max(egui::pos2(0.0, pad), egui::pos2(1.0, 1.0 - pad))
    }
}

/// 计算当前视口内需要绘制的虚拟化索引范围（左闭右开）
fn visible_range(cur_off: f32, view_span: f32, step: f32, len: usize) -> (usize, usize) {
    if len == 0 || !step.is_finite() || step <= 0.0 {
        return (0, 0);
    }
    let safe_off = if cur_off.is_finite() { cur_off.max(0.0) } else { 0.0 };
    let safe_span = if view_span.is_finite() { view_span.max(0.0) } else { 0.0 };
    let first = ((safe_off / step).floor() as usize)
        .saturating_sub(2)
        .min(len);
    let last = (((safe_off + safe_span) / step).ceil() as usize + 3).min(len);
    (first, last.max(first))
}

#[allow(clippy::too_many_arguments)]
pub fn show_filmstrip(
    parent_ui: &mut egui::Ui,
    ctx: &egui::Context,
    dock: DockSide,
    files: &[PathBuf],
    current_index: usize,
    scroll_to_active: bool,
    cache: &mut ImageCache,
    thumb_textures: &mut HashMap<PathBuf, egui::TextureHandle>,
) -> FilmstripAction {
    let mut action = FilmstripAction {
        select_index: None,
        open_settings: false,
        drag_out_path: None,
    };

    if files.is_empty() {
        return action;
    }
    let safe_idx = current_index.min(files.len() - 1);

    let frame = egui::Frame::new()
        .fill(theme::bg_surface())
        .inner_margin(Margin::symmetric(6, 6));

    // 先对当前索引附近的 ±6 张预发缩略图请求（不从首图开始）
    let near_start = safe_idx.saturating_sub(6);
    let near_end = (safe_idx + 7).min(files.len());
    for path in &files[near_start..near_end] {
        cache.request_thumb(path);
    }

    let mut uploaded_this_frame = 0usize;
    let max_uploads_per_frame = 6usize;
    let mut pending_uploads = false;

    let mut draw_contents = |ui: &mut egui::Ui, action: &mut FilmstripAction| {
        let mut scroll = if dock.is_horizontal() {
            egui::ScrollArea::horizontal().id_salt("filmstrip_h")
        } else {
            egui::ScrollArea::vertical().id_salt("filmstrip_v")
        };

        let gap = 6.0_f32;
        let slot_size = if dock.is_horizontal() {
            let h = (ui.available_height() - 2.0).clamp(44.0, 260.0);
            let w = (h * 1.45).clamp(60.0, 360.0);
            Vec2::new(w, h)
        } else {
            let w = (ui.available_width() - 2.0).clamp(52.0, 340.0);
            let h = (w * 0.66).clamp(38.0, 224.0);
            Vec2::new(w, h)
        };
        let primary = if dock.is_horizontal() {
            slot_size.x
        } else {
            slot_size.y
        };
        let step = primary + gap;
        let view_span = if dock.is_horizontal() {
            ui.available_width().max(1.0)
        } else {
            ui.available_height().max(1.0)
        };
        let total_primary = (files.len() as f32 * step - gap).max(primary);
        let max_off = (total_primary - view_span).max(0.0);
        let active_target = (safe_idx as f32 * step - view_span * 0.5 + primary * 0.5)
            .clamp(0.0, max_off);

        let smooth_id = egui::Id::new(("rupic_filmstrip_smooth_offset", dock as u8));
        let prev: Option<(f32, f32)> = ctx.data(|d| d.get_temp(smooth_id));
        let (mut cur_off, mut target_off) = match prev {
            Some((c, t)) if c.is_finite() && t.is_finite() => (c.clamp(0.0, max_off), t.clamp(0.0, max_off)),
            _ => (active_target, active_target),
        };

        // 首次打开或大跨度跳转时，直接瞬移到当前图片位置，绝不从首图滑入
        if prev.is_none() || (scroll_to_active && (active_target - cur_off).abs() > view_span * 1.5)
        {
            cur_off = active_target;
            target_off = active_target;
        } else if scroll_to_active {
            target_off = active_target;
        }

        if ui.ui_contains_pointer() {
            let wheel = ctx.input(|i| {
                if i.smooth_scroll_delta.y.abs() > 0.01 {
                    i.smooth_scroll_delta.y
                } else {
                    i.raw_scroll_delta.y
                }
            });
            if wheel.abs() > 0.01 {
                target_off = (target_off - wheel * 1.35).clamp(0.0, max_off);
                ctx.request_repaint();
            }
        }
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
        let alpha = 1.0 - (-dt * 14.0).exp();
        if (target_off - cur_off).abs() > 0.3 {
            cur_off += (target_off - cur_off) * alpha;
            ctx.request_repaint();
        } else {
            cur_off = target_off;
        }
        cur_off = cur_off.clamp(0.0, max_off);
        target_off = target_off.clamp(0.0, max_off);
        ctx.data_mut(|d| d.insert_temp(smooth_id, (cur_off, target_off)));

        scroll = if dock.is_horizontal() {
            scroll.horizontal_scroll_offset(cur_off)
        } else {
            scroll.vertical_scroll_offset(cur_off)
        };

        scroll.auto_shrink([false, false]).show(ui, |ui| {
            // O(1) 虚拟化：一次性分配总尺寸画布，仅渲染当前可见窗口内的条目
            let content_size = if dock.is_horizontal() {
                Vec2::new(total_primary, slot_size.y)
            } else {
                Vec2::new(slot_size.x, total_primary)
            };
            let (content_rect, _) = ui.allocate_exact_size(content_size, Sense::hover());
            let (first_vis, last_vis) = visible_range(cur_off, view_span, step, files.len());

            for idx in first_vis..last_vis {
                let path = &files[idx];
                let is_active = idx == safe_idx;
                let min_pos = if dock.is_horizontal() {
                    Pos2::new(content_rect.left() + idx as f32 * step, content_rect.top())
                } else {
                    Pos2::new(content_rect.left(), content_rect.top() + idx as f32 * step)
                };
                let rect = Rect::from_min_size(min_pos, slot_size);
                let resp = ui.interact(
                    rect,
                    egui::Id::new(("filmstrip_slot", idx)),
                    Sense::click_and_drag(),
                );
                if resp.dragged_by(egui::PointerButton::Primary) {
                    let drag_dist = ctx.input(|i| {
                        match (i.pointer.press_origin(), i.pointer.latest_pos()) {
                            (Some(a), Some(b)) => a.distance(b),
                            _ => 0.0,
                        }
                    });
                    if drag_dist > 12.0 {
                        action.drag_out_path = Some(path.clone());
                    }
                }

                cache.request_thumb(path);
                if !thumb_textures.contains_key(path) {
                    if let Some((w, h, rgba)) = cache.get_thumb(path) {
                        if uploaded_this_frame < max_uploads_per_frame {
                            let color_img = egui::ColorImage::from_rgba_unmultiplied(
                                [*w as usize, *h as usize],
                                rgba,
                            );
                            let tex = ctx.load_texture(
                                format!("thumb:{}", path.display()),
                                color_img,
                                egui::TextureOptions::LINEAR,
                            );
                            thumb_textures.insert(path.clone(), tex);
                            uploaded_this_frame += 1;
                        } else {
                            pending_uploads = true;
                        }
                    }
                }

                let bg = if is_active {
                    theme::accent_bg()
                } else if resp.hovered() {
                    theme::bg_pill_hover()
                } else {
                    theme::card_placeholder()
                };
                ui.painter().rect_filled(rect, CornerRadius::same(6), bg);

                if let Some(tex) = thumb_textures.get(path) {
                    let uv = cover_uv(tex.size_vec2(), rect.size());
                    let img = egui::Image::from_texture(tex)
                        .uv(uv)
                        .corner_radius(CornerRadius::same(6));
                    img.paint_at(ui, rect);
                } else {
                    let label = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("IMG")
                        .to_uppercase();
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(10.0),
                        theme::text_muted(),
                    );
                }

                if is_active {
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::same(6),
                        Stroke::new(2.0_f32, theme::accent()),
                        egui::StrokeKind::Inside,
                    );
                } else if resp.hovered() {
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::same(6),
                        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 70)),
                        egui::StrokeKind::Inside,
                    );
                }

                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default();
                let resp = resp.on_hover_tip(name);
                if resp.clicked() {
                    action.select_index = Some(idx);
                }
                resp.context_menu(|ui| {
                    if ui.button(i18n::tr(Tr::DockSettings)).clicked() {
                        action.open_settings = true;
                        ui.close_menu();
                    }
                });
            }
        });
    };

    match dock {
        DockSide::Bottom => {
            egui::TopBottomPanel::bottom("rupic_filmstrip_bottom")
                .resizable(true)
                .default_height(88.0)
                .height_range(56.0..=260.0)
                .frame(frame)
                .show_inside(parent_ui, |ui| draw_contents(ui, &mut action));
        }
        DockSide::Top => {
            egui::TopBottomPanel::top("rupic_filmstrip_top")
                .resizable(true)
                .default_height(88.0)
                .height_range(56.0..=260.0)
                .frame(frame)
                .show_inside(parent_ui, |ui| draw_contents(ui, &mut action));
        }
        DockSide::Left => {
            egui::SidePanel::left("rupic_filmstrip_left")
                .resizable(true)
                .default_width(140.0)
                .width_range(76.0..=360.0)
                .frame(frame)
                .show_inside(parent_ui, |ui| draw_contents(ui, &mut action));
        }
        DockSide::Right => {
            egui::SidePanel::right("rupic_filmstrip_right")
                .resizable(true)
                .default_width(140.0)
                .width_range(76.0..=360.0)
                .frame(frame)
                .show_inside(parent_ui, |ui| draw_contents(ui, &mut action));
        }
    }

    if pending_uploads {
        ctx.request_repaint();
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_visible_range_virtualization() {
        assert_eq!(visible_range(0.0, 800.0, 100.0, 0), (0, 0));
        assert_eq!(visible_range(0.0, 800.0, 100.0, 30), (0, 11));
        let (s, e) = visible_range(250_000.0, 1000.0, 100.0, 50_000);
        assert_eq!((s, e), (2498, 2513));
        assert!(e - s <= 20);
        assert_eq!(visible_range(f32::NAN, 800.0, 100.0, 30), (0, 11));
    }
}
