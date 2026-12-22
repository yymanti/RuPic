use std::collections::HashMap;
use std::path::PathBuf;

use eframe::egui::{self, Color32, CornerRadius, Margin, Rect, Sense, Stroke, Vec2};

use crate::cache::ImageCache;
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
            Self::Top => "上",
            Self::Bottom => "下",
            Self::Left => "左",
            Self::Right => "右",
        }
    }
}

pub struct FilmstripAction {
    pub select_index: Option<usize>,
    pub open_settings: bool,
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
    };

    if files.is_empty() {
        return action;
    }

    let frame = egui::Frame::new()
        .fill(theme::bg_surface())
        .inner_margin(Margin::symmetric(6, 6));

    // 先对当前索引附近的 ±12 张预发缩略图请求
    let near_start = current_index.saturating_sub(12);
    let near_end = (current_index + 13).min(files.len());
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

        // 缩略图栏丝滑滚轮/切换滚动动画
        let smooth_id = egui::Id::new(("rupic_filmstrip_smooth_offset", dock as u8));
        let (mut cur_off, mut target_off): (f32, f32) = ctx
            .data(|d| d.get_temp(smooth_id))
            .unwrap_or((0.0_f32, 0.0_f32));

        let step = if dock.is_horizontal() {
            let h = (ui.available_height() - 2.0).clamp(44.0, 260.0);
            (h * 1.45).clamp(60.0, 360.0) + 6.0
        } else {
            let w = (ui.available_width() - 2.0).clamp(52.0, 340.0);
            (w * 0.66).clamp(38.0, 224.0) + 6.0
        };
        let view_span = if dock.is_horizontal() {
            ui.available_width()
        } else {
            ui.available_height()
        };
        let max_off = (files.len() as f32 * step - view_span).max(0.0);

        if scroll_to_active {
            target_off = (current_index as f32 * step - view_span * 0.5 + step * 0.5)
                .clamp(0.0, max_off);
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
        ctx.data_mut(|d| d.insert_temp(smooth_id, (cur_off, target_off)));

        scroll = if dock.is_horizontal() {
            scroll.horizontal_scroll_offset(cur_off)
        } else {
            scroll.vertical_scroll_offset(cur_off)
        };

        scroll.auto_shrink([false, false]).show(ui, |ui| {
            let slot_size = if dock.is_horizontal() {
                let h = (ui.available_height() - 2.0).clamp(44.0, 260.0);
                let w = (h * 1.45).clamp(60.0, 360.0);
                Vec2::new(w, h)
            } else {
                let w = (ui.available_width() - 2.0).clamp(52.0, 340.0);
                let h = (w * 0.66).clamp(38.0, 224.0);
                Vec2::new(w, h)
            };

            let mut layout_fn = |ui: &mut egui::Ui, action: &mut FilmstripAction| {
                for (idx, path) in files.iter().enumerate() {
                    let is_active = idx == current_index;
                    let (rect, resp) = ui.allocate_exact_size(slot_size, Sense::click());

                    let is_visible = ui.is_rect_visible(rect);
                    if is_visible {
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
                    } else if is_visible {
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
                        if scroll_to_active {
                            resp.scroll_to_me(Some(egui::Align::Center));
                        }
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
                        if ui.button("停靠设置...").clicked() {
                            action.open_settings = true;
                            ui.close_menu();
                        }
                    });
                }
            };

            if dock.is_horizontal() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 0.0);
                    layout_fn(ui, action);
                });
            } else {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 6.0);
                    layout_fn(ui, action);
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
