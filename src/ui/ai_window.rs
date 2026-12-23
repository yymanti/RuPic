//! 独立 AI 识图对比窗口（无边框紧紧吸附在 RuPic 主窗口右侧，高度同步）

use std::path::PathBuf;

use eframe::egui::{self, CornerRadius, Margin, Rect, Sense, Stroke, Vec2};

use crate::ai_vision::{AiCallMode, AiProfileConfig, AiVisionManager};
use crate::ui::icons;
use crate::ui::markdown;
use crate::ui::theme::{self, HoverTipExt};

#[derive(Default)]
pub struct AiWindowAction {
    pub select_path: Option<PathBuf>,
}

fn draw_accent_divider(ui: &mut egui::Ui) {
    ui.add_space(5.0);
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 2.0), Sense::hover());
    let y = rect.center().y;
    ui.painter().line_segment(
        [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
        Stroke::new(1.0_f32, theme::accent()),
    );
    ui.add_space(5.0);
}

#[allow(clippy::too_many_arguments)]
pub fn show_ai_window(
    ctx: &egui::Context,
    parent_outer: Option<Rect>,
    open: &mut bool,
    dock_right: &mut bool,
    active_path: Option<&PathBuf>,
    ai: &mut AiVisionManager,
    profile: &mut AiProfileConfig,
) -> AiWindowAction {
    let mut action = AiWindowAction::default();
    if !*open {
        return action;
    }

    let win_h = parent_outer
        .map(|r| r.height().max(380.0))
        .unwrap_or(720.0);
    let win_w = 420.0_f32;
    let mut builder = egui::ViewportBuilder::default()
        .with_title("RuPic · AI")
        .with_inner_size([win_w, win_h])
        .with_min_inner_size([320.0, 360.0])
        .with_decorations(false);

    if let Some(p) = parent_outer {
        builder = builder.with_position(egui::pos2(p.right() - 1.0, p.top()));
    }

    let vp_id = egui::ViewportId::from_hash_of("rupic_ai_vision_window");
    let mut close_requested = false;

    ctx.show_viewport_immediate(vp_id, builder, |vctx, _class| {
        if vctx.input(|i| i.viewport().close_requested()) {
            close_requested = true;
            return;
        }
        if *dock_right {
            let changed = match (parent_outer, ai.last_parent_outer) {
                (Some(cur), Some(prev)) => {
                    (cur.right() - prev.right()).abs() > 1.0
                        || (cur.top() - prev.top()).abs() > 1.0
                        || (cur.height() - prev.height()).abs() > 1.0
                }
                (Some(_), None) => true,
                _ => false,
            };
            if changed {
                ai.last_parent_outer = parent_outer;
                if let Some(p) = parent_outer {
                    vctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                        p.right() - 1.0,
                        p.top(),
                    )));
                    vctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
                        win_w,
                        p.height().max(360.0),
                    )));
                }
            }
        }

        let rounded_id = egui::Id::new("rupic_ai_dwm_rounded");
        let did_round = vctx.data(|d| d.get_temp::<bool>(rounded_id)).unwrap_or(false);
        if !did_round {
            crate::win_shell::apply_win11_round_by_title("RuPic · AI");
            vctx.data_mut(|d| d.insert_temp(rounded_id, true));
        }

        let active_model = profile.active_provider().model.clone();
        let target_path = ai
            .active_path
            .clone()
            .or_else(|| active_path.cloned())
            .or_else(|| ai.pending_paths.first().cloned());
        let view_key = target_path
            .as_ref()
            .map(|p| (p.clone(), active_model.clone()));
        if !ai.is_busy() && ai.pending_paths.is_empty() && view_key != ai.last_viewed_key {
            ai.last_viewed_key = view_key;
            ai.status = if target_path
                .as_ref()
                .is_some_and(|p| ai.results_cache.contains_key(&(p.clone(), active_model.clone())))
            {
                crate::i18n::t("已加载缓存结果", "Cached result loaded").to_owned()
            } else {
                crate::i18n::t("待机", "Idle").to_owned()
            };
        }
        let display_text = target_path
            .as_ref()
            .map(|p| ai.text_for(p, &active_model).to_owned())
            .unwrap_or_default();

        let mut trigger_send = false;
        let mut send_enter = false;
        let chat_id = egui::Id::new("rupic_ai_chat_input");

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_canvas())
                    .corner_radius(CornerRadius::ZERO)
                    .stroke(Stroke::new(1.0_f32, theme::border_subtle())),
            )
            .show(vctx, |ui| {
                // 顶部标题栏（无系统边框，零阴影缝隙）
                egui::TopBottomPanel::top("rupic_ai_header")
                    .frame(
                        egui::Frame::new()
                            .fill(theme::bg_surface())
                            .inner_margin(Margin::symmetric(12, 8)),
                    )
                    .show_inside(ui, |ui| {
                        let bar_rect = ui.max_rect();
                        if !*dock_right {
                            let drag = ui.interact(
                                egui::Rect::from_min_max(
                                    bar_rect.min,
                                    egui::pos2(
                                        (bar_rect.right() - 40.0).max(bar_rect.left()),
                                        bar_rect.bottom(),
                                    ),
                                ),
                                egui::Id::new("ai_win_drag"),
                                Sense::drag(),
                            );
                            if drag.dragged() {
                                vctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                            }
                        }
                        // 第 1 行：模型名标题（多模型时可切换） + 关闭按钮
                        let active_name = profile.active_name().to_owned();
                        let active_is_local = profile.active_provider().is_local();
                        let active_endpoint = profile.active_provider().endpoint.clone();
                        let active_model = profile.active_provider().model.clone();
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&active_name)
                                    .size(14.0)
                                    .strong()
                                    .color(theme::accent()),
                            );
                            if profile.providers.len() > 1 {
                                let p_popup = ui.make_persistent_id("rupic_ai_provider_popup");
                                let p_open = ui.memory(|m| m.is_popup_open(p_popup));
                                let p_tri = icons::search_scope_button(ui);
                                let p_tri = if !p_open {
                                    p_tri.on_hover_tip(crate::i18n::t("切换 AI 模型", "Switch AI Model"))
                                } else {
                                    p_tri
                                };
                                if p_tri.clicked() {
                                    ui.memory_mut(|m| m.toggle_popup(p_popup));
                                }
                                egui::popup_below_widget(
                                    ui,
                                    p_popup,
                                    &p_tri,
                                    egui::PopupCloseBehavior::CloseOnClick,
                                    |ui| {
                                        ui.set_min_width(150.0);
                                        let mut picked = None;
                                        for (i, prov) in profile.providers.iter().enumerate() {
                                            if ui
                                                .selectable_label(
                                                    i == profile.active_provider_idx,
                                                    crate::ai_vision::display_provider_name(&prov.name),
                                                )
                                                .clicked()
                                            {
                                                picked = Some(i);
                                            }
                                        }
                                        if let Some(i) = picked {
                                            profile.active_provider_idx = i;
                                            profile.save();
                                        }
                                    },
                                );
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if icons::win_close_button(ui)
                                        .on_hover_tip(crate::i18n::t("关闭窗口", "Close"))
                                        .clicked()
                                    {
                                        close_requested = true;
                                    }
                                },
                            );
                        });
                        ui.add_space(4.0);
                        // 第 2 行：模式切换 + 吸附右侧 + 释放模型占用（仅本地）
                        ui.horizontal(|ui| {
                            let mode_label = match ai.call_mode {
                                AiCallMode::Ocr => crate::i18n::tr(crate::i18n::Tr::OcrMode),
                                AiCallMode::Chat => crate::i18n::tr(crate::i18n::Tr::ChatMode),
                            };
                            ui.label(
                                egui::RichText::new(mode_label)
                                    .size(12.0)
                                    .color(theme::text_primary()),
                            );
                            let mode_popup = ui.make_persistent_id("rupic_ai_mode_popup");
                            let mode_open = ui.memory(|m| m.is_popup_open(mode_popup));
                            let tri_resp = icons::search_scope_button(ui);
                            let tri_resp = if !mode_open {
                                tri_resp.on_hover_tip(crate::i18n::t("切换模式", "Switch Mode"))
                            } else {
                                tri_resp
                            };
                            if tri_resp.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(mode_popup));
                            }
                            egui::popup_below_widget(
                                ui,
                                mode_popup,
                                &tri_resp,
                                egui::PopupCloseBehavior::CloseOnClick,
                                |ui| {
                                    ui.set_min_width(110.0);
                                    if ui
                                        .selectable_label(ai.call_mode == AiCallMode::Ocr, crate::i18n::tr(crate::i18n::Tr::OcrMode))
                                        .clicked()
                                    {
                                        ai.call_mode = AiCallMode::Ocr;
                                    }
                                    if ui
                                        .selectable_label(
                                            ai.call_mode == AiCallMode::Chat,
                                            crate::i18n::tr(crate::i18n::Tr::ChatMode),
                                        )
                                        .clicked()
                                    {
                                        ai.call_mode = AiCallMode::Chat;
                                        vctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                                    }
                                },
                            );

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if active_is_local
                                        && theme::pill_button(ui, crate::i18n::tr(crate::i18n::Tr::UnloadModel), false)
                                            .on_hover_tip(crate::i18n::t("卸载当前模型，释放显存与内存", "Unload model to free VRAM/RAM"))
                                            .clicked()
                                    {
                                        ai.unload_async(active_endpoint.clone(), active_model.clone());
                                    }
                                    if theme::pill_button(ui, crate::i18n::tr(crate::i18n::Tr::AiDockRight), *dock_right)
                                        .on_hover_tip(crate::i18n::t("紧贴吸附在主窗口右侧并同步高度", "Dock to right side of main window"))
                                        .clicked()
                                    {
                                        *dock_right = !*dock_right;
                                        ai.last_parent_outer = None;
                                    }
                                },
                            );
                        });
                    });

                // 底部操作栏（固定高度，永不被内容压裁）
                egui::TopBottomPanel::bottom("rupic_ai_footer")
                    .frame(
                        egui::Frame::new()
                            .fill(theme::bg_canvas())
                            .inner_margin(Margin::symmetric(12, 8)),
                    )
                    .show_inside(ui, |ui| match ai.call_mode {
                        AiCallMode::Ocr => {
                            ui.add(
                                egui::TextEdit::singleline(&mut ai.custom_prompt)
                                    .desired_width(f32::INFINITY)
                                    .hint_text(crate::i18n::t("可选：自定义 Prompt（留空则使用上方方案）", "Optional: custom prompt (uses preset if empty)")),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if ai.is_busy() {
                                    if theme::pill_button(ui, crate::i18n::tr(crate::i18n::Tr::Cancel), false).clicked() {
                                        ai.cancel_all();
                                    }
                                } else if !ai.pending_paths.is_empty() {
                                    if let Some(preset) =
                                        profile.ocr_presets.get(ai.selected_ocr_idx)
                                    {
                                        let label = if crate::i18n::is_english() {
                                            format!("Start OCR ({})", ai.pending_paths.len())
                                        } else {
                                            format!("开始识别 ({} 张)", ai.pending_paths.len())
                                        };
                                        if theme::pill_button(ui, &label, true).clicked() {
                                            let batch = std::mem::take(&mut ai.pending_paths);
                                            ai.enqueue_ocr(batch, preset.clone(), profile, true);
                                        }
                                    }
                                } else if let Some(p) = target_path.as_ref() {
                                    if let Some(preset) =
                                        profile.ocr_presets.get(ai.selected_ocr_idx)
                                    {
                                        let has_cache = ai
                                            .results_cache
                                            .contains_key(&(p.clone(), active_model.clone()));
                                        let label = if has_cache {
                                            crate::i18n::tr(crate::i18n::Tr::RerunOcr)
                                        } else {
                                            crate::i18n::tr(crate::i18n::Tr::StartOcr)
                                        };
                                        if theme::pill_button(ui, label, true).clicked() {
                                            ai.enqueue_ocr(
                                                vec![p.clone()],
                                                preset.clone(),
                                                profile,
                                                true,
                                            );
                                        }
                                    }
                                } else {
                                    ui.add_enabled(false, egui::Button::new(crate::i18n::tr(crate::i18n::Tr::StartOcr)));
                                }

                                if !display_text.is_empty() {
                                    let copied_recent = ai
                                        .copied_at
                                        .is_some_and(|t| t.elapsed().as_secs_f32() < 2.0);
                                    let copy_lbl = if copied_recent {
                                        crate::i18n::tr(crate::i18n::Tr::Copied)
                                    } else {
                                        crate::i18n::tr(crate::i18n::Tr::CopyResult)
                                    };
                                    if theme::pill_button(ui, copy_lbl, copied_recent).clicked() {
                                        vctx.copy_text(display_text.clone());
                                        ai.copied_at = Some(std::time::Instant::now());
                                        ai.status = crate::i18n::t("已复制到剪贴板", "Copied to clipboard").to_owned();
                                    }
                                    if copied_recent {
                                        vctx.request_repaint_after(
                                            std::time::Duration::from_millis(200),
                                        );
                                    }
                                let export_items = ai.collect_export_items(
                                    target_path.as_deref(),
                                    &active_model,
                                );
                                if !export_items.is_empty() {
                                    let exp_popup = ui.make_persistent_id("rupic_ai_export_popup");
                                    let exp_label = format!(
                                        "{} \u{25BE}",
                                        crate::i18n::t("导出", "Export")
                                    );
                                    let exp_btn = theme::pill_button(ui, &exp_label, false);
                                    if exp_btn.clicked() {
                                        ui.memory_mut(|m| m.toggle_popup(exp_popup));
                                    }
                                    let mut picked_fmt: Option<(&str, &str, String)> = None;
                                    egui::popup_below_widget(
                                        ui,
                                        exp_popup,
                                        &exp_btn,
                                        egui::PopupCloseBehavior::CloseOnClick,
                                        |ui| {
                                            ui.set_min_width(130.0);
                                            if ui.button("Markdown (.md)").clicked() {
                                                picked_fmt = Some((
                                                    "md",
                                                    "Markdown",
                                                    crate::ai_vision::AiVisionManager::format_export_md(
                                                        &export_items,
                                                        &active_model,
                                                    ),
                                                ));
                                            }
                                            if ui.button("Plain Text (.txt)").clicked() {
                                                picked_fmt = Some((
                                                    "txt",
                                                    "Text",
                                                    crate::ai_vision::AiVisionManager::format_export_txt(
                                                        &export_items,
                                                        &active_model,
                                                    ),
                                                ));
                                            }
                                            if ui.button("JSON (.json)").clicked() {
                                                picked_fmt = Some((
                                                    "json",
                                                    "JSON",
                                                    crate::ai_vision::AiVisionManager::format_export_json(
                                                        &export_items,
                                                        &active_model,
                                                    ),
                                                ));
                                            }
                                        },
                                    );
                                    if let Some((ext, filter_name, content)) = picked_fmt {
                                        let stem = if export_items.len() > 1 {
                                            "batch_ocr".to_owned()
                                        } else {
                                            target_path
                                                .as_ref()
                                                .and_then(|p| p.file_stem())
                                                .and_then(|n| n.to_str())
                                                .map(|s| format!("{s}_ocr"))
                                                .unwrap_or_else(|| "ocr".to_owned())
                                        };
                                        let default_name = format!("{stem}.{ext}");
                                        if let Some(save_path) = rfd::FileDialog::new()
                                            .set_file_name(&default_name)
                                            .add_filter(filter_name, &[ext])
                                            .save_file()
                                        {
                                            match std::fs::write(&save_path, content) {
                                                Ok(()) => {
                                                    ai.status =
                                                        crate::i18n::t("已导出", "Exported")
                                                            .to_owned()
                                                }
                                                Err(e) => {
                                                    ai.status = format!(
                                                        "{}{e}",
                                                        crate::i18n::t(
                                                            "导出失败：",
                                                            "Export failed: "
                                                        )
                                                    )
                                                }
                                            }
                                        }
                                    }
                                }
                                }
                            });
                        }
                        AiCallMode::Chat => {
                            ui.horizontal(|ui| {
                                if ai.is_busy() {
                                    if theme::pill_button(ui, crate::i18n::tr(crate::i18n::Tr::Cancel), false).clicked() {
                                        ai.cancel_all();
                                    }
                                } else if target_path.is_some() {
                                    if theme::pill_button(ui, crate::i18n::tr(crate::i18n::Tr::Send), true).clicked() {
                                        trigger_send = true;
                                    }
                                } else {
                                    ui.add_enabled(false, egui::Button::new(crate::i18n::tr(crate::i18n::Tr::Send)));
                                }
                                if let Some(p) = target_path.as_ref() {
                                    if theme::pill_button(ui, crate::i18n::tr(crate::i18n::Tr::ClearChat), false).clicked() {
                                        ai.chat_history.remove(&(p.clone(), active_model.clone()));
                                    }
                                }
                            });
                        }
                    });

                // 中间主内容区（自动填满标题栏与底栏之间的全部剩余空间）
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(theme::bg_canvas())
                            .inner_margin(Margin::symmetric(12, 8)),
                    )
                    .show_inside(ui, |ui| {
                        ui.label(
                            egui::RichText::new(&ai.status)
                                .size(11.0)
                                .color(theme::text_muted()),
                        );
                        ui.add_space(4.0);
                        let title = target_path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .and_then(|n| n.to_str())
                            .unwrap_or_else(|| crate::i18n::tr(crate::i18n::Tr::NoImageSelected));
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(title)
                                    .size(12.0)
                                    .strong()
                                    .color(theme::text_primary()),
                            )
                            .truncate(),
                        );
                        ui.add_space(6.0);

                        match ai.call_mode {
                            AiCallMode::Ocr => {
                                if ai.batch_paths.len() > 1 {
                                    let total = ai.batch_paths.len();
                                    let done = ai.batch_done.min(total);
                                    let frac = done as f32 / total as f32;
                                    ui.add(
                                        egui::ProgressBar::new(frac)
                                            .text(format!(
                                                "{}: {done} / {total}",
                                                crate::i18n::t("批量识图进度", "Batch OCR")
                                            ))
                                            .fill(theme::accent())
                                            .desired_height(16.0),
                                    );
                                    ui.add_space(6.0);
                                }
                                // OCR 方案预设选择
                                if !profile.ocr_presets.is_empty() {
                                    if ai.selected_ocr_idx >= profile.ocr_presets.len() {
                                        ai.selected_ocr_idx = 0;
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                                        for (i, preset) in profile.ocr_presets.iter().enumerate() {
                                            if theme::pill_button(
                                                ui,
                                                crate::ai_vision::display_ocr_preset_name(&preset.name),
                                                ai.selected_ocr_idx == i,
                                            )
                                            .clicked()
                                            {
                                                ai.selected_ocr_idx = i;
                                            }
                                        }
                                    });
                                    ui.add_space(6.0);
                                }

                                let queue_list = if !ai.queue.is_empty() {
                                    &ai.queue
                                } else {
                                    &ai.pending_paths
                                };
                                if queue_list.len() > 1 {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            egui::RichText::new(if crate::i18n::is_english() {
                                                format!("Queue ({}):", queue_list.len())
                                            } else {
                                                format!("队列 ({}):", queue_list.len())
                                            })
                                            .size(11.0)
                                            .color(theme::text_muted()),
                                        );
                                        for qp in queue_list.iter().take(10) {
                                            let name = qp
                                                .file_name()
                                                .and_then(|n| n.to_str())
                                                .unwrap_or("?");
                                            let is_act = target_path.as_ref() == Some(qp);
                                            if theme::pill_button(ui, name, is_act).clicked() {
                                                action.select_path = Some(qp.clone());
                                            }
                                        }
                                    });
                                    ui.add_space(6.0);
                                }

                                egui::Frame::new()
                                    .fill(theme::bg_surface())
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(1.0_f32, theme::border_subtle()))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .auto_shrink([false, false])
                                            .show(ui, |ui| {
                                                if display_text.is_empty() {
                                                    ui.label(
                                                        egui::RichText::new(if ai.is_busy() {
                                                            crate::i18n::t("正在等待模型输出...", "Waiting for model output...")
                                                        } else {
                                                            crate::i18n::t("暂无识别结果，点击下方「开始识别」。", "No result yet. Click 'Start OCR' below.")
                                                        })
                                                        .size(12.0)
                                                        .color(theme::text_muted()),
                                                    );
                                                } else {
                                                    markdown::render_markdown(ui, &display_text);
                                                }
                                            });
                                    });
                            }
                            AiCallMode::Chat => {
                                let history = target_path
                                    .as_ref()
                                    .and_then(|p| {
                                        ai.chat_history.get(&(p.clone(), active_model.clone()))
                                    })
                                    .cloned()
                                    .unwrap_or_default();
                                let chat_focused = vctx.memory(|m| m.has_focus(chat_id));
                                let frame_resp = egui::Frame::new()
                                    .fill(theme::bg_surface())
                                    .corner_radius(CornerRadius::same(8))
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if chat_focused {
                                            theme::accent()
                                        } else {
                                            theme::border_subtle()
                                        },
                                    ))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        egui::ScrollArea::vertical()
                                            .auto_shrink([false, false])
                                            .stick_to_bottom(true)
                                            .show(ui, |ui| {
                                                for (idx, (role, text)) in
                                                    history.iter().enumerate()
                                                {
                                                    if idx > 0 {
                                                        draw_accent_divider(ui);
                                                    }
                                                    let is_user = role == "user";
                                                    let prefix = if is_user {
                                                        crate::i18n::t("> 我", "> Me").to_owned()
                                                    } else {
                                                        format!("> {}", profile.active_name())
                                                    };
                                                    ui.label(
                                                        egui::RichText::new(prefix)
                                                            .size(11.0)
                                                            .strong()
                                                            .color(theme::accent()),
                                                    );
                                                    if is_user {
                                                        ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(text)
                                                                    .size(12.0)
                                                                    .color(theme::text_primary()),
                                                            )
                                                            .wrap()
                                                            .selectable(true),
                                                        );
                                                    } else {
                                                        markdown::render_markdown(ui, text);
                                                    }
                                                }
                                                if ai.is_busy() && !ai.streaming_text.is_empty() {
                                                    if !history.is_empty() {
                                                        draw_accent_divider(ui);
                                                    }
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "> {}",
                                                            profile.active_name()
                                                        ))
                                                        .size(11.0)
                                                        .strong()
                                                        .color(theme::accent()),
                                                    );
                                                    markdown::render_markdown(
                                                        ui,
                                                        &ai.streaming_text,
                                                    );
                                                }
                                                if !ai.is_busy() {
                                                    if !history.is_empty() {
                                                        draw_accent_divider(ui);
                                                    }
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            egui::RichText::new(">")
                                                                .size(12.5)
                                                                .strong()
                                                                .color(theme::accent()),
                                                        );
                                                        let r = ui.add(
                                                            egui::TextEdit::singleline(
                                                                &mut ai.chat_input,
                                                            )
                                                            .id(chat_id)
                                                            .desired_width(f32::INFINITY)
                                                            .frame(false)
                                                            .hint_text(crate::i18n::t("输入问题并回车发送...", "Type a question and press Enter...")),
                                                        );
                                                        if r.clicked() {
                                                            r.request_focus();
                                                            vctx.send_viewport_cmd(
                                                                egui::ViewportCommand::Focus,
                                                            );
                                                        }
                                                        if r.has_focus() {
                                                            vctx.request_repaint_after(
                                                                std::time::Duration::from_millis(
                                                                    250,
                                                                ),
                                                            );
                                                        }
                                                        if r.lost_focus()
                                                            && vctx.input(|i| {
                                                                i.key_pressed(egui::Key::Enter)
                                                            })
                                                        {
                                                            send_enter = true;
                                                        }
                                                    });
                                                }
                                            });
                                    });
                                if frame_resp.response.clicked() {
                                    vctx.memory_mut(|m| m.request_focus(chat_id));
                                    vctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                                }
                            }
                        }
                    });
            });

        if (trigger_send || send_enter) && !ai.is_busy() {
            if let Some(p) = target_path.as_ref() {
                let msg = std::mem::take(&mut ai.chat_input);
                if !msg.trim().is_empty() {
                    ai.send_chat(p.clone(), msg, profile);
                }
                vctx.memory_mut(|m| m.request_focus(chat_id));
            }
        }
    });

    if close_requested {
        *open = false;
    }
    action
}
