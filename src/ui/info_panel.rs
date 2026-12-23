use std::path::Path;

use eframe::egui::{self, CornerRadius, Margin, Stroke};

use crate::i18n;
use crate::image_loader::DecodedImage;
use crate::ui::theme::{self, HoverTipExt};

/// 图片信息悬浮面板：点击卡片以外任意区域自动收起
pub fn show_info_panel(
    ctx: &egui::Context,
    path: &Path,
    img: Option<&DecodedImage>,
    open: &mut bool,
    just_opened: bool,
) {
    if !*open {
        return;
    }

    let inner = egui::Window::new(i18n::t("图片信息 (I)", "Image Info (I)"))
        .collapsible(false)
        .resizable(false)
        .default_width(280.0)
        .max_width(280.0)
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-14.0, 64.0))
        .frame(
            egui::Frame::new()
                .fill(theme::bg_surface_translucent())
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(14))
                .stroke(Stroke::new(1.0_f32, theme::border_subtle())),
        )
        .show(ctx, |ui| {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_else(|| i18n::tr(i18n::Tr::UnknownFile));
            ui.add(
                egui::Label::new(
                    egui::RichText::new(name)
                        .strong()
                        .color(theme::text_primary()),
                )
                .truncate(),
            )
            .on_hover_tip(name);
            ui.add_space(6.0);

            egui::Grid::new("exif_info_grid")
                .num_columns(2)
                .spacing([14.0, 5.0])
                .show(ui, |ui| {
                    let parent_str = path
                        .parent()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    ui.label(egui::RichText::new(i18n::t("路径", "Path")).color(theme::text_muted()));
                    ui.add(
                        egui::Label::new(&parent_str).truncate(),
                    )
                    .on_hover_tip(&parent_str);
                    ui.end_row();

                    if let Some(d) = img {
                        ui.label(egui::RichText::new(i18n::t("格式", "Format")).color(theme::text_muted()));
                        ui.label(&d.format_name);
                        ui.end_row();

                        ui.label(egui::RichText::new(i18n::t("分辨率", "Dimensions")).color(theme::text_muted()));
                        ui.label(format!("{} × {}", d.orig_width, d.orig_height));
                        ui.end_row();

                        ui.label(egui::RichText::new(i18n::t("文件大小", "Size")).color(theme::text_muted()));
                        ui.label(theme::format_bytes(d.file_size));
                        ui.end_row();

                        if let Some(ref dt) = d.modified_display {
                            ui.label(egui::RichText::new(i18n::t("日期", "Date")).color(theme::text_muted()));
                            ui.label(dt);
                            ui.end_row();
                        }

                        if d.page_count > 1 {
                            ui.label(egui::RichText::new(i18n::t("页数", "Pages")).color(theme::text_muted()));
                            ui.label(format!("{} / {}", d.current_page + 1, d.page_count));
                            ui.end_row();
                        }

                        if let Some(ref icc) = d.icc_profile {
                            ui.label(egui::RichText::new(i18n::t("色彩空间", "Color Space")).color(theme::text_muted()));
                            ui.add(egui::Label::new(icc).truncate())
                                .on_hover_tip(icc);
                            ui.end_row();
                        }

                        if let Some(ref cam) = d.exif.camera {
                            ui.label(egui::RichText::new(i18n::t("相机", "Camera")).color(theme::text_muted()));
                            ui.label(cam);
                            ui.end_row();
                        }
                        if let Some(ref exp) = d.exif.exposure {
                            ui.label(egui::RichText::new(i18n::t("快门", "Shutter")).color(theme::text_muted()));
                            ui.label(exp);
                            ui.end_row();
                        }
                        if let Some(ref ap) = d.exif.aperture {
                            ui.label(egui::RichText::new(i18n::t("光圈", "Aperture")).color(theme::text_muted()));
                            ui.label(ap);
                            ui.end_row();
                        }
                        if let Some(ref iso) = d.exif.iso {
                            ui.label(egui::RichText::new("ISO").color(theme::text_muted()));
                            ui.label(iso);
                            ui.end_row();
                        }
                        if let Some(ref fl) = d.exif.focal_length {
                            ui.label(egui::RichText::new(i18n::t("焦距", "Focal Length")).color(theme::text_muted()));
                            ui.label(fl);
                            ui.end_row();
                        }
                    }
                });
        });

    if !just_opened && ctx.input(|i| i.pointer.primary_pressed()) {
        if let Some(resp) = inner {
            let panel_rect = resp.response.rect;
            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                if !panel_rect.contains(pos) {
                    *open = false;
                }
            }
        }
    }
}
