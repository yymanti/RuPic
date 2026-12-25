use std::f32::consts::FRAC_PI_2;

use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, Vec2};

use crate::ui::theme::{self, HoverTipExt};

pub struct ViewerState {
    pub zoom: f32,
    pub target_zoom: f32,
    pub fit_mode: bool,
    pub pan: Vec2,
    pub target_pan: Vec2,
    /// 顺时针旋转步数（0..4，每步 90°）
    pub rotate_steps: u8,
    pub flip_h: bool,
    pub flip_v: bool,
    pub last_image_rect: Rect,
    pub last_wheel_switch: Option<std::time::Instant>,
    pub visible_norm_rect: Option<Rect>,
    pub last_transform_at: Option<std::time::Instant>,
}

impl Default for ViewerState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            target_zoom: 1.0,
            fit_mode: true,
            pan: Vec2::ZERO,
            target_pan: Vec2::ZERO,
            rotate_steps: 0,
            flip_h: false,
            flip_v: false,
            last_image_rect: Rect::NOTHING,
            last_wheel_switch: None,
            visible_norm_rect: None,
            last_transform_at: None,
        }
    }
}

impl ViewerState {
    pub fn reset_view(&mut self) {
        self.fit_mode = true;
        self.zoom = 1.0;
        self.target_zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.target_pan = Vec2::ZERO;
        self.visible_norm_rect = None;
        self.last_transform_at = None;
    }

    pub fn set_actual_size(&mut self) {
        self.fit_mode = false;
        self.zoom = 1.0;
        self.target_zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.target_pan = Vec2::ZERO;
        self.visible_norm_rect = None;
        self.last_transform_at = None;
    }

    pub fn rotate_cw(&mut self) {
        self.rotate_steps = (self.rotate_steps + 1) % 4;
    }

    pub fn rotate_ccw(&mut self) {
        self.rotate_steps = (self.rotate_steps + 3) % 4;
    }

    pub fn effective_zoom(&self, tex_size: Vec2, viewport_size: Vec2) -> f32 {
        if self.fit_mode {
            let (tw, th) = if self.rotate_steps % 2 == 1 {
                (tex_size.y, tex_size.x)
            } else {
                (tex_size.x, tex_size.y)
            };
            if tw <= 0.0 || th <= 0.0 {
                return 1.0;
            }
            (viewport_size.x / tw).min(viewport_size.y / th).min(1.0)
        } else {
            self.zoom
        }
    }
}

#[derive(Debug, Default)]
pub struct CanvasAction {
    pub wheel_step: isize,
    pub open_new_window: bool,
    pub set_wallpaper: bool,
    pub copy_path: bool,
    pub copy_image: bool,
    pub reveal_in_explorer: bool,
    pub download_cloud: bool,
    pub ai_vision: Option<usize>,
    pub show_properties: bool,
    pub toggle_favorite: bool,
    pub move_to_folder: bool,
    pub delete_to_recycle_bin: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn render_image_canvas(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    texture: &egui::TextureHandle,
    state: &mut ViewerState,
    borderless: bool,
    loading_hd: bool,
    allow_open_new_window: bool,
    show_checkerboard: bool,
    wheel_switch_image: bool,
    disable_pan: bool,
    ai_providers: &[(usize, String)],
    detail_overlay: Option<(&egui::TextureHandle, Rect)>,
    is_favorite: bool,
) -> CanvasAction {
    let mut action = CanvasAction::default();
    let available = ui.available_rect_before_wrap();
    let resp = ui.allocate_rect(available, Sense::click_and_drag());
    let tex_size = texture.size_vec2();
    let mut active_zoom = state.effective_zoom(tex_size, available.size());

    // 双击在「适应窗口」与「1:1」之间切换（编辑工具激活时禁用）
    if !disable_pan && resp.double_clicked() {
        if state.fit_mode {
            state.set_actual_size();
        } else {
            state.reset_view();
        }
        active_zoom = state.effective_zoom(tex_size, available.size());
    }

    // 滚轮：按设置切换上一张/下一张 或 无级平滑缩放
    if resp.hovered() {
        let scroll_y = ctx.input(|i| {
            if i.smooth_scroll_delta.y.abs() > 0.01 {
                i.smooth_scroll_delta.y
            } else {
                i.raw_scroll_delta.y
            }
        });
        if scroll_y.abs() > 0.01 {
            let ctrl = ctx.input(|i| i.modifiers.ctrl);
            if wheel_switch_image && !ctrl && !disable_pan {
                let can_step = state
                    .last_wheel_switch
                    .is_none_or(|t| t.elapsed().as_millis() >= 110);
                if can_step {
                    state.last_wheel_switch = Some(std::time::Instant::now());
                    action.wheel_step = if scroll_y > 0.0 { -1 } else { 1 };
                }
            } else {
                let old_target = if state.fit_mode {
                    state.zoom = active_zoom;
                    state.pan = Vec2::ZERO;
                    state.target_pan = Vec2::ZERO;
                    active_zoom
                } else {
                    state.target_zoom
                };
                let factor = (scroll_y * 0.0026).exp();
                let new_target = (old_target * factor).clamp(0.05, 32.0);
                state.fit_mode = false;
                state.target_zoom = new_target;

                if let Some(pointer) = ctx.input(|i| i.pointer.hover_pos()) {
                    let rel = pointer - (available.center() + state.target_pan);
                    state.target_pan -= rel * (new_target / old_target - 1.0);
                }
                state.last_transform_at = Some(std::time::Instant::now());
                ctx.request_repaint();
            }
        }
    }

    // 帧间指数插值，实现 60/120fps 丝滑无级缩放
    if !state.fit_mode {
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
        let alpha = 1.0 - (-dt * 18.0).exp();
        let dz = state.target_zoom - state.zoom;
        let dp = state.target_pan - state.pan;
        if dz.abs() > 0.0008 || dp.length() > 0.2 {
            state.zoom += dz * alpha;
            state.pan += dp * alpha;
            state.last_transform_at = Some(std::time::Instant::now());
            ctx.request_repaint();
        } else {
            state.zoom = state.target_zoom;
            state.pan = state.target_pan;
        }
        active_zoom = state.zoom;
    }

    // 拖拽：编辑工具激活时禁止左键拖动画布
    if !disable_pan && resp.dragged() {
        if borderless && state.fit_mode {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        } else {
            let delta = resp.drag_delta();
            state.pan += delta;
            state.target_pan += delta;
            state.last_transform_at = Some(std::time::Instant::now());
        }
    }

    let center = available.center() + state.pan;
    let angle = state.rotate_steps as f32 * FRAC_PI_2;
    let (cos_a, sin_a) = (angle.cos(), angle.sin());
    let half = tex_size * (active_zoom * 0.5);
    let draw_half = if state.rotate_steps % 2 == 1 {
        Vec2::new(half.y, half.x)
    } else {
        half
    };
    state.last_image_rect = Rect::from_center_size(center, draw_half * 2.0);
    if state.rotate_steps == 0
        && !state.flip_h
        && !state.flip_v
        && !state.fit_mode
        && active_zoom > 1.05
        && state.last_image_rect.width() > 1.0
        && state.last_image_rect.height() > 1.0
    {
        let img_r = state.last_image_rect;
        let vis = img_r.intersect(available);
        if vis.width() > 2.0 && vis.height() > 2.0 {
            let u0 = ((vis.left() - img_r.left()) / img_r.width()).clamp(0.0, 1.0);
            let v0 = ((vis.top() - img_r.top()) / img_r.height()).clamp(0.0, 1.0);
            let u1 = ((vis.right() - img_r.left()) / img_r.width()).clamp(0.0, 1.0);
            let v1 = ((vis.bottom() - img_r.top()) / img_r.height()).clamp(0.0, 1.0);
            state.visible_norm_rect = Some(Rect::from_min_max(Pos2::new(u0, v0), Pos2::new(u1, v1)));
        } else {
            state.visible_norm_rect = None;
        }
    } else {
        state.visible_norm_rect = None;
    }

    let rot = |dx: f32, dy: f32| -> Pos2 {
        Pos2::new(
            center.x + dx * cos_a - dy * sin_a,
            center.y + dx * sin_a + dy * cos_a,
        )
    };

    let (u0, u1) = if state.flip_h { (1.0, 0.0) } else { (0.0, 1.0) };
    let (v0, v1) = if state.flip_v { (1.0, 0.0) } else { (0.0, 1.0) };

    let mut mesh = egui::Mesh::with_texture(texture.id());
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rot(-half.x, -half.y),
        uv: Pos2::new(u0, v0),
        color: Color32::WHITE,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rot(half.x, -half.y),
        uv: Pos2::new(u1, v0),
        color: Color32::WHITE,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rot(half.x, half.y),
        uv: Pos2::new(u1, v1),
        color: Color32::WHITE,
    });
    mesh.vertices.push(egui::epaint::Vertex {
        pos: rot(-half.x, half.y),
        uv: Pos2::new(u0, v1),
        color: Color32::WHITE,
    });
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);

    if show_checkerboard {
        let img_rect = Rect::from_center_size(center, half * 2.0)
            .intersect(Rect::from_min_max(available.min, available.max));
        let tile = 12.0_f32;
        let c1 = Color32::from_gray(if theme::is_light() { 235 } else { 52 });
        let c2 = Color32::from_gray(if theme::is_light() { 210 } else { 38 });
        let p = ui.painter().with_clip_rect(img_rect);
        let nx = ((img_rect.width() / tile).ceil() as usize).min(160);
        let ny = ((img_rect.height() / tile).ceil() as usize).min(120);
        for iy in 0..ny {
            for ix in 0..nx {
                let x = img_rect.left() + ix as f32 * tile;
                let y = img_rect.top() + iy as f32 * tile;
                p.rect_filled(
                    Rect::from_min_size(Pos2::new(x, y), Vec2::splat(tile)),
                    CornerRadius::ZERO,
                    if (ix + iy) % 2 == 0 { c1 } else { c2 },
                );
            }
        }
    }

    ui.painter()
        .with_clip_rect(Rect::from_min_max(available.min, available.max))
        .add(egui::Shape::mesh(mesh));

    if let Some((dtex, dnorm)) = detail_overlay {
        if state.rotate_steps == 0 && !state.flip_h && !state.flip_v {
            let img_r = state.last_image_rect;
            let sub_rect = Rect::from_min_max(
                Pos2::new(
                    img_r.left() + dnorm.min.x * img_r.width(),
                    img_r.top() + dnorm.min.y * img_r.height(),
                ),
                Pos2::new(
                    img_r.left() + dnorm.max.x * img_r.width(),
                    img_r.top() + dnorm.max.y * img_r.height(),
                ),
            );
            let mut dmesh = egui::Mesh::with_texture(dtex.id());
            dmesh.add_rect_with_uv(
                sub_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            ui.painter()
                .with_clip_rect(Rect::from_min_max(available.min, available.max))
                .add(egui::Shape::mesh(dmesh));
        }
    }

    // 右下角缩放胶囊
    let mode_text = if state.fit_mode {
        format!("{} · {:.0}%", crate::i18n::t("适应窗口", "Fit"), active_zoom * 100.0)
    } else if (active_zoom - 1.0).abs() < 0.01 {
        "1:1 · 100%".to_owned()
    } else {
        format!("{} · {:.0}%", crate::i18n::t("缩放", "Zoom"), active_zoom * 100.0)
    };

    let pill_pos = Pos2::new(available.right() - 16.0, available.bottom() - 14.0);
    egui::Area::new(egui::Id::new("viewer_zoom_pill"))
        .fixed_pos(pill_pos)
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let btn = egui::Button::new(
                egui::RichText::new(mode_text)
                    .size(11.5)
                    .color(Color32::from_rgb(232, 234, 240)),
            )
            .wrap_mode(egui::TextWrapMode::Extend)
            .fill(theme::bg_surface_translucent())
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(90, 90, 108, 120),
            ))
            .corner_radius(CornerRadius::same(14));
            if ui
                .add(btn)
                .on_hover_tip(crate::i18n::t("点击切换 适应窗口 / 1:1 原始像素", "Click to toggle Fit / 1:1"))
                .clicked()
            {
                if state.fit_mode {
                    state.set_actual_size();
                } else {
                    state.reset_view();
                }
            }
        });

    if loading_hd {
        let load_pos = Pos2::new(available.left() + 16.0, available.bottom() - 14.0);
        egui::Area::new(egui::Id::new("viewer_hd_loading_pill"))
            .fixed_pos(load_pos)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::bg_surface_translucent())
                    .stroke(Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(90, 90, 108, 120),
                    ))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(12.0));
                            ui.label(
                                egui::RichText::new(crate::i18n::t("载入原图...", "Loading..."))
                                    .size(11.0)
                                    .color(theme::text_muted()),
                            );
                        });
                    });
            });
    }

    if !disable_pan {
        resp.context_menu(|ui| {
            ui.set_min_width(152.0);
            if allow_open_new_window && ui.button(crate::i18n::tr(crate::i18n::Tr::OpenNewWindow)).clicked() {
                action.open_new_window = true;
                ui.close_menu();
            }
            if ui.button(crate::i18n::tr(crate::i18n::Tr::CopyImage)).clicked() {
                action.copy_image = true;
                ui.close_menu();
            }
            if ui.button(crate::i18n::tr(crate::i18n::Tr::CopyImagePath)).clicked() {
                action.copy_path = true;
                ui.close_menu();
            }
            if ui.button(crate::i18n::tr(crate::i18n::Tr::RevealInExplorer)).clicked() {
                action.reveal_in_explorer = true;
                ui.close_menu();
            }
            if ui.button(crate::i18n::tr(crate::i18n::Tr::DownloadCloud)).clicked() {
                action.download_cloud = true;
                ui.close_menu();
            }
            if ai_providers.len() == 1 {
                let (idx, ref name) = ai_providers[0];
                if ui
                    .button(format!(
                        "{}: {name}",
                        crate::i18n::tr(crate::i18n::Tr::CallAiModel)
                    ))
                    .clicked()
                {
                    action.ai_vision = Some(idx);
                    ui.close_menu();
                }
            } else if ai_providers.len() > 1 {
                ui.menu_button(crate::i18n::tr(crate::i18n::Tr::CallAiModel), |ui| {
                    for (idx, name) in ai_providers {
                        if ui.button(name).clicked() {
                            action.ai_vision = Some(*idx);
                            ui.close_menu();
                        }
                    }
                });
            }
            if ui.button(crate::i18n::tr(crate::i18n::Tr::Properties)).clicked() {
                action.show_properties = true;
                ui.close_menu();
            }
            if ui.button(crate::i18n::tr(crate::i18n::Tr::SetWallpaper)).clicked() {
                action.set_wallpaper = true;
                ui.close_menu();
            }
            let fav_label = if is_favorite {
                crate::i18n::t("取消收藏", "Remove from Favorites")
            } else {
                crate::i18n::t("加入收藏", "Add to Favorites")
            };
            if ui.button(fav_label).clicked() {
                action.toggle_favorite = true;
                ui.close_menu();
            }
            if ui.button(crate::i18n::t("移动到文件夹...", "Move to Folder...")).clicked() {
                action.move_to_folder = true;
                ui.close_menu();
            }
            ui.separator();
            if ui.button(crate::i18n::tr(crate::i18n::Tr::DeleteToRecycle)).clicked() {
                action.delete_to_recycle_bin = true;
                ui.close_menu();
            }
        });
    }

    action
}
