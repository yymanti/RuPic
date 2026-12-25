use std::path::PathBuf;

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke};

use crate::ai_vision::{AiProfileConfig, OcrPresetConfig};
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
    custom_palette: &mut Vec<(u8, u8, u8)>,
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
    allow_cloud_thumb_download: &mut bool,
    custom_excluded_dirs: &mut Vec<PathBuf>,
    wheel_switch_image: &mut bool,
    enable_icc_color_mgmt: &mut bool,
    language: &mut Language,
    auto_check_updates: &mut bool,
    update_status_msg: &mut Option<String>,
    on_check_update: &mut bool,
    hidden_dirs: &mut Vec<PathBuf>,
    ai_profile: &mut AiProfileConfig,
    status_msg: &mut Option<String>,
) -> bool {
    if !*open {
        return false;
    }

    let mut changed = false;
    let mut keep_open = *open;

    let title = i18n::t("RuPic · 设置", "RuPic · Settings");
    let (win_w, win_h) = (440.0_f32, 640.0_f32);
    let mut builder = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([win_w, win_h])
        .with_min_inner_size([390.0, 440.0])
        .with_decorations(false);
    if let Some(mon) = ctx.input(|i| i.viewport().monitor_size) {
        builder = builder.with_position(egui::pos2(
            ((mon.x - win_w) * 0.5).max(0.0),
            ((mon.y - win_h) * 0.5).max(0.0),
        ));
    }

    let vp_id = egui::ViewportId::from_hash_of("rupic_settings_viewport");
    ctx.show_viewport_immediate(vp_id, builder, |vctx, _class| {
        if vctx.input(|i| i.viewport().close_requested()) {
            keep_open = false;
            return;
        }
        let rounded_id = egui::Id::new("rupic_settings_dwm_rounded");
        let did_round = vctx.data(|d| d.get_temp::<bool>(rounded_id)).unwrap_or(false);
        if !did_round {
            win_shell::apply_win11_round_by_title(title);
            vctx.data_mut(|d| d.insert_temp(rounded_id, true));
        }
        let centered_id = egui::Id::new("rupic_settings_centered");
        if !vctx.data(|d| d.get_temp::<bool>(centered_id)).unwrap_or(false) {
            if let Some(mon) = vctx.input(|i| i.viewport().monitor_size) {
                let sz = vctx
                    .input(|i| i.viewport().outer_rect)
                    .map(|r| r.size())
                    .unwrap_or(egui::vec2(win_w, win_h));
                let pos = egui::pos2(((mon.x - sz.x) * 0.5).max(0.0), ((mon.y - sz.y) * 0.5).max(0.0));
                vctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
                vctx.data_mut(|d| d.insert_temp(centered_id, true));
            }
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_surface())
                    .inner_margin(Margin::same(16))
                    .stroke(Stroke::new(1.0_f32, theme::border_subtle())),
            )
            .show(vctx, |ui| {
                let ctx = vctx;
                let scroll_max_h = (ctx.screen_rect().height() - 108.0).max(240.0);
                // 自定义标题栏：支持拖动移动独立窗口
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(i18n::t("设置", "Settings"))
                            .size(15.0)
                            .strong()
                            .color(theme::text_primary()),
                    );
                    let drag_w = (ui.available_width() - 32.0).max(40.0);
                    let (_, drag_resp) = ui.allocate_exact_size(
                        egui::vec2(drag_w, 22.0),
                        egui::Sense::drag(),
                    );
                    if drag_resp.dragged_by(egui::PointerButton::Primary) {
                        vctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icons::win_close_button(ui).clicked() {
                            keep_open = false;
                        }
                    });
                });

            ui.add_space(6.0);
            // 顶部横向大号粗体无衬底 Tab：常规 | AI 模型接入
            let tab_id = egui::Id::new("rupic_settings_active_tab");
            let mut active_tab: usize = ctx.data(|d| d.get_temp(tab_id).unwrap_or(0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(20.0, 0.0);
                for (idx, title) in [
                    (0usize, i18n::t("常规", "General")),
                    (1usize, i18n::t("AI 模型接入", "AI Models")),
                ] {
                    let is_act = active_tab == idx;
                    let resp = ui.add(
                        egui::Label::new(
                            egui::RichText::new(title)
                                .size(15.5)
                                .strong()
                                .color(if is_act {
                                    theme::text_primary()
                                } else {
                                    theme::text_muted()
                                }),
                        )
                        .selectable(false)
                        .sense(egui::Sense::click()),
                    );
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if is_act {
                        ui.painter().line_segment(
                            [
                                egui::pos2(resp.rect.left(), resp.rect.bottom() + 4.0),
                                egui::pos2(resp.rect.right(), resp.rect.bottom() + 4.0),
                            ],
                            Stroke::new(2.0_f32, theme::accent()),
                        );
                    }
                    if resp.clicked() {
                        active_tab = idx;
                    }
                }
            });
            ctx.data_mut(|d| d.insert_temp(tab_id, active_tab));

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(10.0);

            if active_tab == 1 {
                let mut ai_changed = false;
                egui::ScrollArea::vertical()
                    .max_height(scroll_max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let en_label = if ai_profile.enabled {
                                i18n::t("已启用", "Enabled")
                            } else {
                                i18n::t("已禁用", "Disabled")
                            };
                            if theme::pill_button(ui, en_label, ai_profile.enabled).clicked() {
                                ai_profile.enabled = !ai_profile.enabled;
                                ai_changed = true;
                            }
                            ui.add_space(6.0);
                            if ui
                                .checkbox(
                                    &mut ai_profile.auto_unload_on_switch,
                                    i18n::t(
                                        "切换模型发送时自动卸载旧本地模型",
                                        "Auto-unload old local model",
                                    ),
                                )
                                .changed()
                            {
                                ai_changed = true;
                            }
                            /*
                            // 已内置主流 AI 预设模板，暂时隐藏导入/导出/恢复默认按钮（保留代码）
                            ui.separator();
                            if theme::pill_button(ui, "导入配置文件", false).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("INI 配置", &["ini", "cfg", "txt"])
                                    .pick_file()
                                {
                                    match std::fs::read_to_string(&path) {
                                        Ok(text) => {
                                            let parsed = AiProfileConfig::parse(&text);
                                            for p in parsed.providers {
                                                if let Some(existing) = ai_profile
                                                    .providers
                                                    .iter_mut()
                                                    .find(|x| x.name == p.name && !p.name.is_empty())
                                                {
                                                    *existing = p;
                                                } else {
                                                    ai_profile.providers.push(p);
                                                }
                                            }
                                            if !parsed.ocr_presets.is_empty() {
                                                ai_profile.ocr_presets = parsed.ocr_presets;
                                            }
                                            ai_profile.save();
                                            *status_msg = Some("已导入 AI 配置文件".to_owned());
                                        }
                                        Err(e) => {
                                            *status_msg = Some(format!("读取失败：{e}"));
                                        }
                                    }
                                }
                            }
                            if theme::pill_button(ui, "导出空白模板", false).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_file_name("ai_profile_template.ini")
                                    .add_filter("INI 配置", &["ini"])
                                    .save_file()
                                {
                                    match std::fs::write(&path, AiProfileConfig::blank_template()) {
                                        Ok(()) => *status_msg = Some("已导出空白模板".to_owned()),
                                        Err(e) => *status_msg = Some(format!("导出失败：{e}")),
                                    }
                                }
                            }
                            if theme::pill_button(ui, "恢复默认", false).clicked() {
                                *ai_profile = AiProfileConfig::default();
                                ai_changed = true;
                            }
                            */
                        });

                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(i18n::t("已配置 AI 模型", "Configured AI Models"))
                                    .size(12.5)
                                    .strong()
                                    .color(theme::text_primary()),
                            );
                            let add_btn = theme::pill_button(
                                ui,
                                i18n::t("+ 添加预设", "+ Add Preset"),
                                false,
                            );
                            let preset_popup = ui.make_persistent_id("ai_add_preset_popup");
                            if add_btn.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(preset_popup));
                            }
                            egui::popup_below_widget(
                                ui,
                                preset_popup,
                                &add_btn,
                                egui::PopupCloseBehavior::CloseOnClick,
                                |ui| {
                                    ui.set_min_width(190.0);
                                    ui.label(
                                        egui::RichText::new(i18n::t("本地模型", "Local Models"))
                                            .size(10.5)
                                            .color(theme::text_muted()),
                                    );
                                    for preset in
                                        crate::ai_vision::AiProviderConfig::builtin_local_presets()
                                    {
                                        if ui.selectable_label(false, &preset.name).clicked() {
                                            ai_profile.providers.push(preset);
                                            ai_profile.active_provider_idx =
                                                ai_profile.providers.len() - 1;
                                            ai_changed = true;
                                        }
                                    }
                                    ui.separator();
                                    ui.label(
                                        egui::RichText::new(i18n::t("云端模型", "Cloud Models"))
                                            .size(10.5)
                                            .color(theme::text_muted()),
                                    );
                                    for preset in
                                        crate::ai_vision::AiProviderConfig::builtin_cloud_presets()
                                    {
                                        if ui.selectable_label(false, &preset.name).clicked() {
                                            ai_profile.providers.push(preset);
                                            ai_profile.active_provider_idx =
                                                ai_profile.providers.len() - 1;
                                            ai_changed = true;
                                        }
                                    }
                                    ui.separator();
                                    if ui.selectable_label(false, i18n::t("自定义空白模型", "Custom Blank Model")).clicked() {
                                        ai_profile.providers.push(
                                            crate::ai_vision::AiProviderConfig {
                                                enabled: true,
                                                name: i18n::t("自定义模型", "Custom Model").to_owned(),
                                                endpoint: "https://".to_owned(),
                                                model: String::new(),
                                                api_key: String::new(),
                                                auto_launch: false,
                                            },
                                        );
                                        ai_profile.active_provider_idx =
                                            ai_profile.providers.len() - 1;
                                        ai_changed = true;
                                    }
                                },
                            );
                            if ai_profile.providers.len() > 1
                                && theme::pill_button(
                                    ui,
                                    i18n::t("删除当前", "Remove"),
                                    false,
                                )
                                .clicked()
                            {
                                let idx = ai_profile
                                    .active_provider_idx
                                    .min(ai_profile.providers.len() - 1);
                                ai_profile.providers.remove(idx);
                                if ai_profile.active_provider_idx >= ai_profile.providers.len() {
                                    ai_profile.active_provider_idx =
                                        ai_profile.providers.len().saturating_sub(1);
                                }
                                ai_changed = true;
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                            for (i, p) in ai_profile.providers.iter().enumerate() {
                                let base = if p.name.trim().is_empty() {
                                    i18n::t("未命名", "Untitled")
                                } else {
                                    crate::ai_vision::display_provider_name(p.name.as_str())
                                };
                                let label = if p.enabled {
                                    base.to_owned()
                                } else {
                                    format!("{base} ({})", i18n::t("停用", "Off"))
                                };
                                if theme::pill_button(
                                    ui,
                                    &label,
                                    i == ai_profile.active_provider_idx,
                                )
                                .clicked()
                                {
                                    ai_profile.active_provider_idx = i;
                                    ai_changed = true;
                                }
                            }
                        });
                        ui.add_space(8.0);
                        let prov = ai_profile.active_provider_mut();
                        if ui
                            .checkbox(
                                &mut prov.enabled,
                                i18n::t(
                                    "启用此模型（出现在右键二级选单中）",
                                    "Enable in context menu",
                                ),
                            )
                            .changed()
                        {
                            ai_changed = true;
                        }
                        ui.add_space(4.0);
                        egui::Grid::new("ai_model_grid")
                            .num_columns(2)
                            .spacing([8.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(i18n::t("方案名称", "Name")).size(11.5).color(theme::text_muted()));
                                if ui.add(egui::TextEdit::singleline(&mut prov.name).desired_width(210.0)).changed() {
                                    ai_changed = true;
                                }
                                ui.end_row();
                                ui.label(egui::RichText::new(i18n::t("API 地址", "Endpoint")).size(11.5).color(theme::text_muted()));
                                if ui.add(egui::TextEdit::singleline(&mut prov.endpoint).desired_width(210.0)).changed() {
                                    ai_changed = true;
                                }
                                ui.end_row();
                                ui.label(egui::RichText::new("Model ID").size(11.5).color(theme::text_muted()));
                                if ui.add(egui::TextEdit::singleline(&mut prov.model).desired_width(210.0)).changed() {
                                    ai_changed = true;
                                }
                                ui.end_row();
                                ui.label(egui::RichText::new("API Key").size(11.5).color(theme::text_muted()));
                                if ui.add(egui::TextEdit::singleline(&mut prov.api_key).desired_width(210.0)).changed() {
                                    ai_changed = true;
                                }
                                ui.end_row();
                            });
                        if prov.is_local() {
                            if ui
                                .checkbox(
                                    &mut prov.auto_launch,
                                    i18n::t("离线时自动拉起本地 llama-server", "Auto-launch local llama-server if offline"),
                                )
                                .changed()
                            {
                                ai_changed = true;
                            }
                        } else {
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new(i18n::t("云端 HTTPS 接口将自动走系统代理并需要填写 API Key", "Cloud HTTPS endpoints use system proxy and require an API Key"))
                                    .size(11.0)
                                    .color(theme::text_muted()),
                            );
                        }

                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(8.0);

                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(i18n::t("OCR 模式方案", "OCR Presets"))
                                    .size(12.5)
                                    .strong()
                                    .color(theme::text_primary()),
                            );
                            if theme::pill_button(ui, i18n::t("+ 添加方案", "+ Add Preset"), false).clicked() {
                                ai_profile.ocr_presets.push(OcrPresetConfig {
                                    name: i18n::t("新方案", "New Preset").to_owned(),
                                    max_edge: 1600,
                                    jpeg_quality: 90,
                                    prompt: String::new(),
                                });
                                ai_changed = true;
                            }
                        });
                        ui.add_space(6.0);
                        let mut del_idx: Option<usize> = None;
                        for (i, preset) in ai_profile.ocr_presets.iter_mut().enumerate() {
                            egui::Frame::new()
                                .fill(theme::bg_canvas())
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(8))
                                .stroke(Stroke::new(1.0_f32, theme::border_subtle()))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(&mut preset.name)
                                                    .desired_width(110.0)
                                                    .hint_text(i18n::t("方案名", "Preset Name")),
                                            )
                                            .changed()
                                        {
                                            ai_changed = true;
                                        }
                                        ui.label(egui::RichText::new(i18n::t("长边", "Max Edge")).size(11.0).color(theme::text_muted()));
                                        if ui
                                            .add(egui::DragValue::new(&mut preset.max_edge).range(512..=4096).speed(64))
                                            .changed()
                                        {
                                            ai_changed = true;
                                        }
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui.small_button(i18n::tr(i18n::Tr::Delete)).clicked() {
                                                del_idx = Some(i);
                                            }
                                        });
                                    });
                                    ui.add_space(4.0);
                                    if ui
                                        .add(
                                            egui::TextEdit::multiline(&mut preset.prompt)
                                                .desired_rows(2)
                                                .desired_width(f32::INFINITY)
                                                .hint_text(i18n::t("输入该 OCR 方案的提示词 Prompt...", "Enter prompt for this OCR preset...")),
                                        )
                                        .changed()
                                    {
                                        ai_changed = true;
                                    }
                                });
                            ui.add_space(4.0);
                        }
                        if let Some(i) = del_idx {
                            ai_profile.ocr_presets.remove(i);
                            ai_changed = true;
                        }

                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(i18n::t(
                                "对话模式：在 AI 窗口顶部的模式下拉中切换即可多轮提问。",
                                "Chat Mode: Switch mode in the AI window header for multi-turn Q&A.",
                            ))
                                .size(11.0)
                                .color(theme::text_muted()),
                        );
                        if let Some(ref msg) = status_msg {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(msg).size(11.0).color(theme::accent()));
                        }
                    });
                if ai_changed {
                    ai_profile.save();
                }
                return;
            }

            egui::ScrollArea::vertical()
                .max_height(scroll_max_h)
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
                egui::RichText::new(i18n::tr(i18n::Tr::Appearance))
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for (mode, label) in [
                    (ThemeMode::System, i18n::tr(i18n::Tr::FollowSystem)),
                    (ThemeMode::Light, i18n::tr(i18n::Tr::ThemeLight)),
                    (ThemeMode::Dark, i18n::tr(i18n::Tr::ThemeDark)),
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
                    egui::RichText::new(i18n::tr(i18n::Tr::AccentColor))
                        .size(11.5)
                        .color(theme::text_muted()),
                );
                let sys_sel = custom_accent.is_none();
                if theme::pill_button(ui, i18n::tr(i18n::Tr::SystemAccent), sys_sel).clicked() && !sys_sel {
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
                for &(r, g, b) in custom_palette.iter() {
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
                let picker_id = egui::Id::new("rupic_color_picker_open");
                let mut picker_open: bool = ctx.data(|d| d.get_temp(picker_id).unwrap_or(false));
                let (pr, presp) =
                    ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
                ui.painter().circle_stroke(
                    pr.center(),
                    8.0,
                    Stroke::new(1.2_f32, theme::text_muted()),
                );
                ui.painter().line_segment(
                    [pr.center() - egui::vec2(3.5, 0.0), pr.center() + egui::vec2(3.5, 0.0)],
                    Stroke::new(1.3_f32, theme::text_primary()),
                );
                ui.painter().line_segment(
                    [pr.center() - egui::vec2(0.0, 3.5), pr.center() + egui::vec2(0.0, 3.5)],
                    Stroke::new(1.3_f32, theme::text_primary()),
                );
                if presp.on_hover_tip(i18n::t("自定义配色", "Custom Color")).clicked() {
                    picker_open = !picker_open;
                    ctx.data_mut(|d| d.insert_temp(picker_id, picker_open));
                }
            });
            let picker_id = egui::Id::new("rupic_color_picker_open");
            if ctx.data(|d| d.get_temp(picker_id).unwrap_or(false)) {
                let rgb_id = egui::Id::new("rupic_color_picker_rgb");
                let mut rgb: [u8; 3] = ctx.data(|d| d.get_temp(rgb_id).unwrap_or([96, 165, 250]));
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(theme::bg_canvas())
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(8))
                    .stroke(Stroke::new(1.0_f32, theme::border_subtle()))
                    .show(ui, |ui| {
                        let mut c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                        if egui::color_picker::color_picker_color32(
                            ui,
                            &mut c,
                            egui::color_picker::Alpha::Opaque,
                        ) {
                            rgb = [c.r(), c.g(), c.b()];
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label("R");
                            ui.add(egui::DragValue::new(&mut rgb[0]).range(0..=255));
                            ui.label("G");
                            ui.add(egui::DragValue::new(&mut rgb[1]).range(0..=255));
                            ui.label("B");
                            ui.add(egui::DragValue::new(&mut rgb[2]).range(0..=255));
                        });
                        ui.add_space(6.0);
                        if theme::pill_button(ui, i18n::t("加入配色方案", "Add to Palette"), true).clicked() {
                            let tup = (rgb[0], rgb[1], rgb[2]);
                            if !custom_palette.contains(&tup) {
                                custom_palette.push(tup);
                            }
                            *custom_accent = Some(tup);
                            theme::set_custom_accent(ctx, Some(tup));
                            changed = true;
                            ctx.data_mut(|d| d.insert_temp(picker_id, false));
                        }
                    });
                ctx.data_mut(|d| d.insert_temp(rgb_id, rgb));
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new(i18n::tr(i18n::Tr::FilmstripDockPos))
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
                egui::RichText::new(i18n::t("默认图库布局", "Default Layout"))
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::pill_button(
                    ui,
                    i18n::t("网格", "Grid"),
                    *gallery_layout == GalleryLayout::Grid,
                )
                .clicked()
                    && *gallery_layout != GalleryLayout::Grid
                {
                    *gallery_layout = GalleryLayout::Grid;
                    changed = true;
                }
                if theme::pill_button(
                    ui,
                    i18n::t("瀑布流", "Masonry"),
                    *gallery_layout == GalleryLayout::Masonry,
                )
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
                egui::RichText::new(i18n::t("文件夹与侧栏", "Folders & Sidebar"))
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            if ui
                .checkbox(
                    recursive_default,
                    i18n::t("包含子文件夹", "Include subfolders"),
                )
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(
                    show_dir_tree,
                    i18n::t("默认展开左侧层级树", "Expand sidebar tree by default"),
                )
                .changed()
            {
                changed = true;
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new(i18n::t("图库扫描过滤", "Library Scan Filters"))
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            if ui
                .checkbox(
                    filter_small_images,
                    i18n::t("过滤小图片", "Filter small images"),
                )
                .changed()
            {
                changed = true;
            }
            if *filter_small_images {
                ui.indent("small_filter_thresholds", |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(i18n::t("最小体积", "Min size"))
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
                            egui::RichText::new(i18n::t("最小边长", "Min edge"))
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
                .checkbox(
                    filter_corrupt_images,
                    i18n::t("过滤已损坏的图片", "Filter corrupted images"),
                )
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(
                    avoid_network_and_cloud,
                    i18n::t(
                        "避开网络位置与云端占位文件（OneDrive 等）",
                        "Skip network & cloud placeholders (OneDrive, etc.)",
                    ),
                )
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(
                    allow_cloud_thumb_download,
                    i18n::t(
                        "允许从云端拉取缩略图（不下载原图）",
                        "Fetch cloud thumbnails without downloading originals",
                    ),
                )
                .changed()
            {
                changed = true;
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(i18n::t("自定义排除目录", "Excluded folders"))
                        .size(11.5)
                        .color(theme::text_muted()),
                );
                if theme::pill_button(ui, i18n::t("添加目录", "Add Folder"), false).clicked() {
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
                        if theme::pill_button(ui, i18n::tr(i18n::Tr::Remove), false).clicked() {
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
                egui::RichText::new(i18n::tr(i18n::Tr::ViewerInteraction))
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            if ui
                .checkbox(wheel_switch_image, i18n::tr(i18n::Tr::WheelSwitchImg))
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(enable_icc_color_mgmt, i18n::tr(i18n::Tr::EnableIcc))
                .changed()
            {
                changed = true;
            }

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
                egui::RichText::new(i18n::tr(i18n::Tr::HiddenFolders))
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            if hidden_dirs.is_empty() {
                ui.label(
                    egui::RichText::new(i18n::tr(i18n::Tr::NoHiddenFolders))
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
                        if theme::pill_button(ui, i18n::tr(i18n::Tr::Restore), false).clicked() {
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
                egui::RichText::new(i18n::t("文件格式默认打开", "File Format Associations"))
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            let assoc_id = egui::Id::new("rupic_file_assoc_set");
            let mut assoc_set: std::collections::HashSet<String> = ctx
                .data(|d| d.get_temp(assoc_id))
                .unwrap_or_else(win_shell::get_associated_exts);
            ui.label(
                egui::RichText::new(i18n::t("常见格式（默认推荐）", "Common Formats (Recommended)"))
                    .size(11.0)
                    .color(theme::text_muted()),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                for &ext in win_shell::COMMON_IMAGE_EXTS {
                    let sel = assoc_set.contains(ext);
                    if theme::pill_button(ui, ext, sel).clicked() {
                        if sel {
                            assoc_set.remove(ext);
                        } else {
                            assoc_set.insert(ext.to_owned());
                        }
                    }
                }
            });
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(i18n::t("专业与 RAW 格式（默认不勾选）", "Pro & RAW Formats"))
                    .size(11.0)
                    .color(theme::text_muted()),
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                for &ext in win_shell::PRO_IMAGE_EXTS {
                    let sel = assoc_set.contains(ext);
                    if theme::pill_button(ui, ext, sel).clicked() {
                        if sel {
                            assoc_set.remove(ext);
                        } else {
                            assoc_set.insert(ext.to_owned());
                        }
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::pill_button(ui, i18n::t("应用关联", "Apply"), true).clicked() {
                    let list: Vec<String> = assoc_set.iter().cloned().collect();
                    match win_shell::apply_file_associations(&list) {
                        Ok(()) => {
                            *status_msg = Some(
                                i18n::t(
                                    "已更新文件格式关联（可在系统默认应用中设为主看图器）",
                                    "File associations updated (set default in Windows Settings)",
                                )
                                .to_owned(),
                            );
                        }
                        Err(e) => *status_msg = Some(e),
                    }
                }
                if theme::pill_button(ui, i18n::t("仅选常见", "Common Only"), false).clicked() {
                    assoc_set = win_shell::COMMON_IMAGE_EXTS
                        .iter()
                        .map(|s| (*s).to_owned())
                        .collect();
                }
                if theme::pill_button(ui, i18n::t("系统默认应用", "Default Apps"), false).clicked()
                {
                    win_shell::open_windows_default_apps();
                }
            });
            ctx.data_mut(|d| d.insert_temp(assoc_id, assoc_set));

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new(i18n::tr(i18n::Tr::ExplorerContextMenu))
                    .size(12.5)
                    .strong()
                    .color(theme::text_primary()),
            );
            ui.add_space(4.0);
            let registered = win_shell::is_context_menu_registered();
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(i18n::tr(i18n::Tr::StatusLabel))
                        .size(11.5)
                        .color(theme::text_muted()),
                );
                if registered {
                    ui.label(
                        egui::RichText::new(i18n::tr(i18n::Tr::Registered))
                            .size(11.5)
                            .color(Color32::from_rgb(74, 222, 128)),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(i18n::tr(i18n::Tr::NotRegistered))
                            .size(11.5)
                            .color(theme::text_muted()),
                    );
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::pill_button(ui, i18n::tr(i18n::Tr::RegisterMenu), !registered).clicked() {
                    match win_shell::register_context_menu() {
                        Ok(()) => *status_msg = Some(i18n::t("已注册「在此处打开 RuPic」", "Registered 'Open RuPic Here'").to_owned()),
                        Err(e) => *status_msg = Some(format!("{}{e}", i18n::t("注册失败：", "Register failed: "))),
                    }
                }
                if theme::pill_button(ui, i18n::tr(i18n::Tr::UnregisterMenu), false).clicked() {
                    match win_shell::unregister_context_menu() {
                        Ok(()) => *status_msg = Some(i18n::t("已卸载右键菜单", "Context menu unregistered").to_owned()),
                        Err(e) => *status_msg = Some(format!("{}{e}", i18n::t("卸载失败：", "Unregister failed: "))),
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
        if !keep_open {
            vctx.data_mut(|d| {
                d.remove::<bool>(rounded_id);
                d.remove::<bool>(centered_id);
            });
        }
    });

    *open = keep_open;
    changed
}
