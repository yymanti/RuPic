use std::path::PathBuf;

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke};

use crate::config::{GalleryLayout, StartupScreen, ThemeMode};
use crate::i18n::{self, Language};
use crate::ui::filmstrip::DockSide;
use crate::ui::icons;
use crate::ui::theme::{self, HoverTipExt};
use crate::win_shell;

#[allow(clippy::too_many_arguments)]
pub fn show_settings_panel(
    ctx: &egui::Context,
    open: &mut bool,
    theme_mode: &mut ThemeMode,
    custom_accent: &mut Option<(u8, u8, u8)>,
    startup_screen: &mut StartupScreen,
    filmstrip_dock: &mut DockSide,
    gallery_layout: &mut GalleryLayout,
    show_dir_tree: &mut bool,
    recursive_default: &mut bool,
    filter_small_images: &mut bool,
    min_image_edge: &mut u32,
    min_image_kb: &mut u64,
    filter_corrupt_images: &mut bool,
    avoid_network_and_cloud: &mut bool,
    custom_excluded_dirs: &mut Vec<PathBuf>,
    wheel_switch_image: &mut bool,
    enable_icc_color_mgmt: &mut bool,
    language: &mut Language,
    auto_check_updates: &mut bool,
    update_status_msg: &mut Option<String>,
    on_check_update: &mut bool,
    hidden_dirs: &mut Vec<PathBuf>,
    status_msg: &mut Option<String>,
) -> bool {
    if !*open {
        return false;
    }

    let mut changed = false;
    let mut keep_open = *open;

    egui::Window::new("rupic_settings_window")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .default_width(340.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .frame(
            egui::Frame::new()
                .fill(theme::bg_surface())
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(16))
                .stroke(Stroke::new(1.0_f32, theme::border_subtle())),
        )
        .show(ctx, |ui| {
            // 自定义标题栏：无快捷键文字，右侧使用统一圆角矩形关闭图标
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(i18n::t("设置", "Settings"))
                        .size(15.0)
                        .strong()
                        .color(theme::text_primary()),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::win_close_button(ui).clicked() {
                        keep_open = false;
                    }
                });
            });

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(10.0);

            egui::ScrollArea::vertical()
                .max_height(520.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {

            ui.label(
                egui::RichText::new(i18n::t("界面语言", "Language"))
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (lang, label) in [
                    (Language::System, i18n::t("跟随系统", "System")),
                    (Language::ZhCn, "简体中文"),
                    (Language::EnUs, "English"),
                ] {
                    let selected = *language == lang;
                    if theme::pill_button(ui, label, selected).clicked() && !selected {
                        *language = lang;
                        i18n::set_language(lang);
                        changed = true;
                    }
                }
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new(i18n::t("默认打开界面", "Startup Screen"))
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (scr, label) in [
                    (StartupScreen::Remember, i18n::t("记住上次", "Last View")),
                    (StartupScreen::Home, i18n::t("主界面", "Home")),
                    (StartupScreen::Library, i18n::t("图库界面", "Library")),
                ] {
                    let selected = *startup_screen == scr;
                    if theme::pill_button(ui, label, selected).clicked() && !selected {
                        *startup_screen = scr;
                        changed = true;
                    }
                }
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new("外观主题")
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (mode, label) in [
                    (ThemeMode::System, "跟随系统"),
                    (ThemeMode::Light, "浅色"),
                    (ThemeMode::Dark, "深色"),
                ] {
                    let selected = *theme_mode == mode;
                    if theme::pill_button(ui, label, selected).clicked() && !selected {
                        *theme_mode = mode;
                        theme::set_theme_mode(ctx, mode);
                        changed = true;
                    }
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("主题色")
                        .size(11.5)
                        .color(theme::text_muted()),
                );
                let sys_sel = custom_accent.is_none();
                if theme::pill_button(ui, "系统", sys_sel).clicked() && !sys_sel {
                    *custom_accent = None;
                    theme::set_custom_accent(ctx, None);
                    changed = true;
                }
                for (r, g, b) in [
                    (59u8, 130u8, 246u8),  // 天蓝
                    (99, 102, 241),        // 靛蓝
                    (168, 85, 247),        // 紫罗兰
                    (236, 72, 153),        // 玫红
                    (245, 158, 11),        // 琥珀橙
                    (16, 185, 129),        // 翡翠绿
                ] {
                    let is_sel = *custom_accent == Some((r, g, b));
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
                    ui.painter().circle_filled(
                        rect.center(),
                        if is_sel { 8.5 } else { 7.5 },
                        Color32::from_rgb(r, g, b),
                    );
                    if is_sel {
                        ui.painter().circle_stroke(
                            rect.center(),
                            9.5,
                            Stroke::new(1.5_f32, theme::text_primary()),
                        );
                    }
                    if resp.clicked() && !is_sel {
                        *custom_accent = Some((r, g, b));
                        theme::set_custom_accent(ctx, Some((r, g, b)));
                        changed = true;
                    }
                }
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new("缩略图通览栏停靠位置")
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for side in [DockSide::Top, DockSide::Bottom, DockSide::Left, DockSide::Right] {
                    let selected = *filmstrip_dock == side;
                    if theme::pill_button(ui, side.label(), selected).clicked() && !selected {
                        *filmstrip_dock = side;
                        changed = true;
                    }
                }
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new("默认图库布局")
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::pill_button(ui, "网格", *gallery_layout == GalleryLayout::Grid).clicked()
                    && *gallery_layout != GalleryLayout::Grid
                {
                    *gallery_layout = GalleryLayout::Grid;
                    changed = true;
                }
                if theme::pill_button(ui, "瀑布流", *gallery_layout == GalleryLayout::Masonry)
                    .clicked()
                    && *gallery_layout != GalleryLayout::Masonry
                {
                    *gallery_layout = GalleryLayout::Masonry;
                    changed = true;
                }
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new("文件夹与侧栏")
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            if ui.checkbox(recursive_default, "包含子文件夹").changed() {
                changed = true;
            }
            if ui.checkbox(show_dir_tree, "默认展开左侧层级树").changed() {
                changed = true;
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new("图库扫描过滤")
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            if ui
                .checkbox(filter_small_images, "过滤小图片")
                .changed()
            {
                changed = true;
            }
            if *filter_small_images {
                ui.indent("small_filter_thresholds", |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("最小体积")
                                .size(11.5)
                                .color(theme::text_muted()),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(min_image_kb)
                                    .range(0..=10_240)
                                    .suffix(" KB"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new("最小边长")
                                .size(11.5)
                                .color(theme::text_muted()),
                        );
                        if ui
                            .add(
                                egui::DragValue::new(min_image_edge)
                                    .range(16..=2048)
                                    .suffix(" px"),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });
                });
            }
            if ui
                .checkbox(filter_corrupt_images, "过滤已损坏的图片")
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(
                    avoid_network_and_cloud,
                    "避开网络位置与云端占位文件（OneDrive 等）",
                )
                .changed()
            {
                changed = true;
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("自定义排除目录")
                        .size(11.5)
                        .color(theme::text_muted()),
                );
                if theme::pill_button(ui, "添加目录", false).clicked() {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        if !custom_excluded_dirs.contains(&dir) {
                            custom_excluded_dirs.push(dir);
                            changed = true;
                        }
                    }
                }
            });
            if !custom_excluded_dirs.is_empty() {
                let mut remove_idx: Option<usize> = None;
                for (i, d) in custom_excluded_dirs.iter().enumerate() {
                    let disp = d.display().to_string();
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [220.0, 20.0],
                            egui::Label::new(
                                egui::RichText::new(&disp)
                                    .size(11.5)
                                    .color(theme::text_muted()),
                            )
                            .truncate(),
                        )
                        .on_hover_tip(&disp);
                        if theme::pill_button(ui, "移除", false).clicked() {
                            remove_idx = Some(i);
                        }
                    });
                }
                if let Some(i) = remove_idx {
                    custom_excluded_dirs.remove(i);
                    changed = true;
                }
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new("看图交互")
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            if ui
                .checkbox(
                    wheel_switch_image,
                    "鼠标滚轮切换上一张 / 下一张（按住 Ctrl + 滚轮缩放）",
                )
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(
                    enable_icc_color_mgmt,
                    "启用 ICC 色彩管理（自动转换至 sRGB）",
                )
                .changed()
            {
                changed = true;
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new("RuPic Space")
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            let space_running = crate::rupic_space::is_daemon_running();
            let conflicts = crate::rupic_space::detect_space_conflicts();
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(i18n::t("当前状态：", "Status: "))
                        .size(11.5)
                        .color(theme::text_muted()),
                );
                if space_running {
                    ui.label(
                        egui::RichText::new(i18n::t("运行中", "Running"))
                            .size(11.5)
                            .color(Color32::from_rgb(74, 222, 128)),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(i18n::t("未运行", "Stopped"))
                            .size(11.5)
                            .color(theme::text_muted()),
                    );
                }
            });
            if !conflicts.is_empty() {
                let joined = conflicts.join(", ");
                ui.label(
                    egui::RichText::new(if i18n::is_english() {
                        format!("Detected {joined}: image files only coexistence mode")
                    } else {
                        format!("检测到 {joined} 正在运行，已启用仅接管图片共存模式")
                    })
                    .size(11.0)
                    .color(Color32::from_rgb(245, 158, 11)),
                );
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::pill_button(
                    ui,
                    i18n::t("启动 RuPic Space", "Start RuPic Space"),
                    !space_running,
                )
                .clicked()
                {
                    match crate::rupic_space::spawn_daemon() {
                        Ok(()) => {
                            *status_msg = Some(
                                i18n::t("已启动 RuPic Space", "RuPic Space started").to_owned(),
                            )
                        }
                        Err(e) => *status_msg = Some(e),
                    }
                }
                if theme::pill_button(
                    ui,
                    i18n::t("停止 RuPic Space", "Stop RuPic Space"),
                    false,
                )
                .clicked()
                {
                    crate::rupic_space::stop_daemon();
                    *status_msg =
                        Some(i18n::t("已停止 RuPic Space", "RuPic Space stopped").to_owned());
                }
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new(i18n::t("软件更新", "Updates"))
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!(
                    "{} v{}",
                    i18n::t("当前版本：", "Current version: "),
                    crate::updater::current_version()
                ))
                .size(11.5)
                .color(theme::text_muted()),
            );
            if ui
                .checkbox(
                    auto_check_updates,
                    i18n::t("启动时自动检查更新", "Check for updates on startup"),
                )
                .changed()
            {
                changed = true;
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if theme::pill_button(
                    ui,
                    i18n::t("立即检查更新", "Check for Updates"),
                    false,
                )
                .clicked()
                {
                    *on_check_update = true;
                    *update_status_msg =
                        Some(i18n::t("正在检查更新...", "Checking for updates...").to_owned());
                }
                if let Some(ref msg) = update_status_msg {
                    ui.label(egui::RichText::new(msg).size(11.0).color(theme::accent()));
                }
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new("已屏蔽的文件夹")
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            if hidden_dirs.is_empty() {
                ui.label(
                    egui::RichText::new("暂无已屏蔽的文件夹")
                        .size(11.5)
                        .color(theme::text_muted()),
                );
            } else {
                let mut restore_idx: Option<usize> = None;
                for (i, d) in hidden_dirs.iter().enumerate() {
                    let disp = d.display().to_string();
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [220.0, 20.0],
                            egui::Label::new(
                                egui::RichText::new(&disp)
                                    .size(11.5)
                                    .color(theme::text_muted()),
                            )
                            .truncate(),
                        )
                        .on_hover_tip(&disp);
                        if theme::pill_button(ui, "恢复", false).clicked() {
                            restore_idx = Some(i);
                        }
                    });
                }
                if let Some(i) = restore_idx {
                    hidden_dirs.remove(i);
                    changed = true;
                }
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new("Windows 资源管理器右键菜单")
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            let registered = win_shell::is_context_menu_registered();
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("当前状态：")
                        .size(11.5)
                        .color(theme::text_muted()),
                );
                if registered {
                    ui.label(
                        egui::RichText::new("已注册")
                            .size(11.5)
                            .color(Color32::from_rgb(74, 222, 128)),
                    );
                } else {
                    ui.label(
                        egui::RichText::new("未注册")
                            .size(11.5)
                            .color(theme::text_muted()),
                    );
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::pill_button(ui, "注册右键菜单", !registered).clicked() {
                    match win_shell::register_context_menu() {
                        Ok(()) => *status_msg = Some("已注册「在此处打开 RuPic」".to_owned()),
                        Err(e) => *status_msg = Some(format!("注册失败：{e}")),
                    }
                }
                if theme::pill_button(ui, "卸载右键菜单", false).clicked() {
                    match win_shell::unregister_context_menu() {
                        Ok(()) => *status_msg = Some("已卸载右键菜单".to_owned()),
                        Err(e) => *status_msg = Some(format!("卸载失败：{e}")),
                    }
                }
            });
            if let Some(ref msg) = status_msg {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(msg)
                        .size(11.0)
                        .color(theme::accent()),
                );
            }
                });
        });

    *open = keep_open;
    changed
}
