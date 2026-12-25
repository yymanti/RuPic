use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crossbeam_channel::Receiver;
use eframe::egui::{self, Color32, CornerRadius, Margin, Sense, Stroke, Vec2};

use crate::cache::ImageCache;
use crate::dedup::{
    has_all_checked_group, smart_select_redundant, DedupEvent, DedupGroup, DedupProgress,
    DedupScope, GroupKind, SimilarityLevel,
};
use crate::ui::icons;
use crate::ui::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DedupFilterTab {
    All,
    Exact,
    Similar,
}

pub enum DedupDeleteEvent {
    ChunkDone {
        deleted: Vec<PathBuf>,
        failed: usize,
    },
    Finished {
        total_deleted: usize,
        total_failed: usize,
    },
}

pub struct DedupState {
    pub open: bool,
    pub scope: DedupScope,
    pub include_similar: bool,
    pub level: SimilarityLevel,
    pub protect_app_assets: bool,
    pub skipped_protected: usize,
    pub filter_tab: DedupFilterTab,
    pub scanning: bool,
    pub progress: DedupProgress,
    pub cancel: Arc<AtomicBool>,
    pub rx: Option<Receiver<DedupEvent>>,
    pub groups: Vec<DedupGroup>,
    pub confirm_delete: bool,
    pub deleting: bool,
    pub delete_done: usize,
    pub delete_total: usize,
    pub delete_rx: Option<Receiver<DedupDeleteEvent>>,
}

impl Default for DedupState {
    fn default() -> Self {
        Self {
            open: false,
            scope: DedupScope::CurrentFolderRecursive,
            include_similar: true,
            level: SimilarityLevel::Balanced,
            protect_app_assets: true,
            skipped_protected: 0,
            filter_tab: DedupFilterTab::All,
            scanning: false,
            progress: DedupProgress::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            rx: None,
            groups: Vec::new(),
            confirm_delete: false,
            deleting: false,
            delete_done: 0,
            delete_total: 0,
            delete_rx: None,
        }
    }
}

impl DedupState {
    pub fn poll_events(&mut self) -> bool {
        let mut changed = false;
        let mut finished = false;
        if let Some(ref rx) = self.rx {
            while let Ok(ev) = rx.try_recv() {
                changed = true;
                match ev {
                    DedupEvent::Progress(p) => {
                        self.progress = p;
                    }
                    DedupEvent::Finished {
                        groups,
                        skipped_protected,
                    } => {
                        self.groups = groups;
                        self.skipped_protected = skipped_protected;
                        self.scanning = false;
                        self.confirm_delete = false;
                        finished = true;
                    }
                }
            }
        }
        if finished {
            self.rx = None;
        }
        changed
    }

    pub fn prune_deleted(&mut self, deleted: &[PathBuf]) {
        let set: std::collections::HashSet<&PathBuf> = deleted.iter().collect();
        for g in &mut self.groups {
            g.items.retain(|it| !set.contains(&it.path));
        }
        self.groups.retain(|g| g.items.len() >= 2);
        self.confirm_delete = false;
    }
}

#[derive(Default)]
pub struct DedupAction {
    pub start_scan: bool,
    pub delete_paths: Vec<PathBuf>,
    pub open_preview: Option<PathBuf>,
    pub reveal_in_explorer: Option<PathBuf>,
}

pub fn show_dedup_window(
    ctx: &egui::Context,
    state: &mut DedupState,
    has_current_dir: bool,
    cache: &mut ImageCache,
    thumb_textures: &mut HashMap<PathBuf, egui::TextureHandle>,
) -> DedupAction {
    let mut action = DedupAction::default();
    if !state.open {
        return action;
    }

    if !has_current_dir && state.scope != DedupScope::WholeLibrary {
        state.scope = DedupScope::WholeLibrary;
    }

    let title = crate::i18n::t("RuPic · 智能图片清理", "RuPic · Smart Duplicate Cleaner");
    let (win_w, win_h) = (920.0_f32, 640.0_f32);
    let mut builder = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([win_w, win_h])
        .with_min_inner_size([640.0, 440.0])
        .with_decorations(false);
    if let Some(mon) = ctx.input(|i| i.viewport().monitor_size) {
        builder = builder.with_position(egui::pos2(
            ((mon.x - win_w) * 0.5).max(0.0),
            ((mon.y - win_h) * 0.5).max(0.0),
        ));
    }

    let vp_id = egui::ViewportId::from_hash_of("rupic_dedup_viewport");
    let mut close_requested = false;

    ctx.show_viewport_immediate(vp_id, builder, |vctx, _class| {
        if vctx.input(|i| i.viewport().close_requested()) {
            close_requested = true;
            return;
        }

        let rounded_id = egui::Id::new("rupic_dedup_dwm_rounded");
        if !vctx.data(|d| d.get_temp::<bool>(rounded_id)).unwrap_or(false) {
            crate::win_shell::apply_win11_round_by_title(title);
            vctx.data_mut(|d| d.insert_temp(rounded_id, true));
        }

        let centered_id = egui::Id::new("rupic_dedup_centered");
        if !vctx.data(|d| d.get_temp::<bool>(centered_id)).unwrap_or(false) {
            if let Some(mon) = vctx.input(|i| i.viewport().monitor_size) {
                let sz = vctx
                    .input(|i| i.viewport().outer_rect)
                    .map(|r| r.size())
                    .unwrap_or(Vec2::new(win_w, win_h));
                let pos = egui::pos2(((mon.x - sz.x) * 0.5).max(0.0), ((mon.y - sz.y) * 0.5).max(0.0));
                vctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
                vctx.data_mut(|d| d.insert_temp(centered_id, true));
            }
        }

        // 无边框边缘缩放
        let is_max = vctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if !is_max {
            if let Some(pos) = vctx.input(|i| i.pointer.hover_pos()) {
                let rect = vctx.screen_rect();
                let m = 6.0_f32;
                let left = pos.x - rect.left() <= m;
                let right = rect.right() - pos.x <= m;
                let top = pos.y - rect.top() <= m;
                let bottom = rect.bottom() - pos.y <= m;
                if !(top && pos.x > rect.right() - 140.0) {
                    let dir = match (left, right, top, bottom) {
                        (true, _, true, _) => {
                            Some((egui::ResizeDirection::NorthWest, egui::CursorIcon::ResizeNwSe))
                        }
                        (_, true, true, _) => {
                            Some((egui::ResizeDirection::NorthEast, egui::CursorIcon::ResizeNeSw))
                        }
                        (true, _, _, true) => {
                            Some((egui::ResizeDirection::SouthWest, egui::CursorIcon::ResizeNeSw))
                        }
                        (_, true, _, true) => {
                            Some((egui::ResizeDirection::SouthEast, egui::CursorIcon::ResizeNwSe))
                        }
                        (true, _, _, _) => {
                            Some((egui::ResizeDirection::West, egui::CursorIcon::ResizeHorizontal))
                        }
                        (_, true, _, _) => {
                            Some((egui::ResizeDirection::East, egui::CursorIcon::ResizeHorizontal))
                        }
                        (_, _, true, _) => {
                            Some((egui::ResizeDirection::North, egui::CursorIcon::ResizeVertical))
                        }
                        (_, _, _, true) => {
                            Some((egui::ResizeDirection::South, egui::CursorIcon::ResizeVertical))
                        }
                        _ => None,
                    };
                    if let Some((resize_dir, cursor)) = dir {
                        vctx.set_cursor_icon(cursor);
                        if vctx.input(|i| i.pointer.primary_pressed()) {
                            vctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(resize_dir));
                        }
                    }
                }
            }
        }

        // 顶部控制栏（自定义标题栏 + 扫描工具栏，固定不滚动）
        egui::TopBottomPanel::top("dedup_top_panel")
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_surface())
                    .inner_margin(Margin::symmetric(14, 10))
                    .stroke(Stroke::new(1.0_f32, theme::border_subtle())),
            )
            .show(vctx, |ui| {
                // 自定义标题栏：支持拖动移动、双击最大化、右上角最小化/最大化/关闭
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(crate::i18n::t(
                            "智能图片清理",
                            "Smart Duplicate Cleaner",
                        ))
                        .size(14.5)
                        .strong()
                        .color(theme::text_primary()),
                    );
                    let drag_w = (ui.available_width() - 104.0).max(24.0);
                    let (_, drag_resp) =
                        ui.allocate_exact_size(Vec2::new(drag_w, 22.0), Sense::click_and_drag());
                    if drag_resp.double_clicked() {
                        vctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                    } else if drag_resp.dragged_by(egui::PointerButton::Primary) {
                        vctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icons::win_close_button(ui).clicked() {
                            close_requested = true;
                        }
                        if icons::win_max_button(ui, is_max).clicked() {
                            vctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                        }
                        if icons::win_min_button(ui).clicked() {
                            vctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                    });
                });
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(crate::i18n::t("范围", "Scope"))
                            .size(12.0)
                            .color(theme::text_muted()),
                    );
                    egui::ComboBox::from_id_salt("dedup_scope_combo")
                        .selected_text(match state.scope {
                            DedupScope::CurrentFolder => {
                                crate::i18n::t("当前文件夹", "Current Folder")
                            }
                            DedupScope::CurrentFolderRecursive => {
                                crate::i18n::t("当前文件夹（含子目录）", "Folder (Subfolders)")
                            }
                            DedupScope::WholeLibrary => {
                                crate::i18n::t("整个图库", "Whole Library")
                            }
                        })
                        .show_ui(ui, |ui| {
                            if has_current_dir {
                                ui.selectable_value(
                                    &mut state.scope,
                                    DedupScope::CurrentFolder,
                                    crate::i18n::t("当前文件夹", "Current Folder"),
                                );
                                ui.selectable_value(
                                    &mut state.scope,
                                    DedupScope::CurrentFolderRecursive,
                                    crate::i18n::t(
                                        "当前文件夹（含子目录）",
                                        "Folder (Subfolders)",
                                    ),
                                );
                            }
                            ui.selectable_value(
                                &mut state.scope,
                                DedupScope::WholeLibrary,
                                crate::i18n::t("整个图库", "Whole Library"),
                            );
                        });

                    ui.add_space(6.0);
                    ui.checkbox(
                        &mut state.include_similar,
                        crate::i18n::t("检测视觉相似", "Visual similar"),
                    );

                    ui.checkbox(
                        &mut state.protect_app_assets,
                        crate::i18n::t("保护软件/游戏资源", "Protect app/game assets"),
                    )
                    .on_hover_text(crate::i18n::t(
                        "自动跳过 Steam/Epic 等游戏目录、含 .exe/.dll/.pak 的软件目录以及 .dds/.tga/.ico 等资源格式",
                        "Automatically skips game/software folders (.exe/.dll/.pak) and asset formats (.dds/.tga/.ico)",
                    ));

                    if state.include_similar {
                        egui::ComboBox::from_id_salt("dedup_level_combo")
                            .selected_text(state.level.label())
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut state.level,
                                    SimilarityLevel::Strict,
                                    SimilarityLevel::Strict.label(),
                                );
                                ui.selectable_value(
                                    &mut state.level,
                                    SimilarityLevel::Balanced,
                                    SimilarityLevel::Balanced.label(),
                                );
                                ui.selectable_value(
                                    &mut state.level,
                                    SimilarityLevel::Loose,
                                    SimilarityLevel::Loose.label(),
                                );
                            });
                    }

                    ui.add_space(8.0);
                    if state.deleting {
                    ui.add_space(8.0);
                    let frac = if state.delete_total > 0 {
                        (state.delete_done as f32 / state.delete_total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .text(format!(
                                "{} ({}/{})",
                                crate::i18n::t("正在移入回收站...", "Moving to Recycle Bin..."),
                                state.delete_done,
                                state.delete_total
                            ))
                            .animate(true),
                    );
                }

                if state.scanning {
                        if theme::pill_button(ui, crate::i18n::t("停止", "Stop"), false).clicked() {
                            state.cancel.store(true, Ordering::Relaxed);
                        }
                    } else if theme::pill_button(
                        ui,
                        crate::i18n::t("开始扫描", "Start Scan"),
                        true,
                    )
                    .clicked()
                    {
                        action.start_scan = true;
                    }
                });

                if state.deleting {
                    ui.add_space(8.0);
                    let frac = if state.delete_total > 0 {
                        (state.delete_done as f32 / state.delete_total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .text(format!(
                                "{} ({}/{})",
                                crate::i18n::t("正在移入回收站...", "Moving to Recycle Bin..."),
                                state.delete_done,
                                state.delete_total
                            ))
                            .animate(true),
                    );
                }

                if state.scanning {
                    ui.add_space(8.0);
                    let frac = if state.progress.total > 0 {
                        (state.progress.done as f32 / state.progress.total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .text(format!(
                                "{} ({}/{})",
                                state.progress.stage, state.progress.done, state.progress.total
                            ))
                            .animate(true),
                    );
                }

                if state.skipped_protected > 0 {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "🛡 {} {} {}",
                            crate::i18n::t("已自动保护", "Protected"),
                            state.skipped_protected,
                            crate::i18n::t("个软件/游戏资源文件", "app/game assets")
                        ))
                        .size(11.5)
                        .color(Color32::from_rgb(52, 211, 153)),
                    );
                }

                if !state.groups.is_empty() {
                    let exact_cnt = state
                        .groups
                        .iter()
                        .filter(|g| g.kind == GroupKind::Exact)
                        .count();
                    let sim_cnt = state
                        .groups
                        .iter()
                        .filter(|g| g.kind == GroupKind::Similar)
                        .count();
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if theme::pill_button(
                            ui,
                            &format!("{} ({})", crate::i18n::t("全部", "All"), state.groups.len()),
                            state.filter_tab == DedupFilterTab::All,
                        )
                        .clicked()
                        {
                            state.filter_tab = DedupFilterTab::All;
                        }
                        if theme::pill_button(
                            ui,
                            &format!("{} ({exact_cnt})", crate::i18n::t("完全相同", "Exact")),
                            state.filter_tab == DedupFilterTab::Exact,
                        )
                        .clicked()
                        {
                            state.filter_tab = DedupFilterTab::Exact;
                        }
                        if theme::pill_button(
                            ui,
                            &format!("{} ({sim_cnt})", crate::i18n::t("视觉相似", "Similar")),
                            state.filter_tab == DedupFilterTab::Similar,
                        )
                        .clicked()
                        {
                            state.filter_tab = DedupFilterTab::Similar;
                        }

                        ui.separator();
                        if ui
                            .small_button(crate::i18n::t("智能勾选冗余", "Smart Select"))
                            .clicked()
                        {
                            smart_select_redundant(&mut state.groups, true);
                            state.confirm_delete = false;
                        }
                        if ui
                            .small_button(crate::i18n::t("取消全选", "Uncheck All"))
                            .clicked()
                        {
                            for g in &mut state.groups {
                                for it in &mut g.items {
                                    it.checked_for_delete = false;
                                }
                            }
                            state.confirm_delete = false;
                        }
                    });
                }
            });

        // 底部安全确认栏（始终固定在独立窗口底部，绝不会被滚动区域遮挡）
        let mut checked_paths: Vec<PathBuf> = Vec::new();
        let mut checked_bytes: u64 = 0;
        for g in &state.groups {
            for it in &g.items {
                if it.checked_for_delete {
                    checked_paths.push(it.path.clone());
                    checked_bytes += it.file_size;
                }
            }
        }
        let unsafe_all = has_all_checked_group(&state.groups);
        let mb = checked_bytes as f64 / (1024.0 * 1024.0);

        egui::TopBottomPanel::bottom("dedup_bottom_panel")
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_surface())
                    .inner_margin(Margin::symmetric(14, 10))
                    .stroke(Stroke::new(1.0_f32, theme::border_subtle())),
            )
            .show(vctx, |ui| {
                ui.horizontal(|ui| {
                    if checked_paths.is_empty() {
                        ui.label(
                            egui::RichText::new(crate::i18n::t(
                                "请勾选要清理的图片，或点击上方「智能勾选冗余」",
                                "Check photos to clean, or click Smart Select above",
                            ))
                            .size(12.0)
                            .color(theme::text_muted()),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} {} {} · {:.1} MB",
                                crate::i18n::t("已选", "Selected"),
                                checked_paths.len(),
                                crate::i18n::t("张", "items"),
                                mb
                            ))
                            .size(12.5)
                            .strong()
                            .color(theme::text_primary()),
                        );
                    }
                    if unsafe_all {
                        ui.label(
                            egui::RichText::new(crate::i18n::t(
                                "⚠ 不能删光整组所有副本",
                                "⚠ Cannot delete all copies in a group",
                            ))
                            .size(11.5)
                            .color(Color32::from_rgb(248, 113, 113)),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_delete = !checked_paths.is_empty()
                            && !unsafe_all
                            && !state.scanning
                            && !state.deleting;
                        if state.confirm_delete && can_delete {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(format!(
                                            "{} ({})",
                                            crate::i18n::t("确认移入回收站", "Confirm Delete"),
                                            checked_paths.len()
                                        ))
                                        .color(Color32::WHITE)
                                        .strong(),
                                    )
                                    .fill(Color32::from_rgb(220, 38, 38))
                                    .corner_radius(CornerRadius::same(6)),
                                )
                                .clicked()
                            {
                                action.delete_paths = checked_paths;
                                state.confirm_delete = false;
                            }
                            if ui.button(crate::i18n::t("取消", "Cancel")).clicked() {
                                state.confirm_delete = false;
                            }
                        } else if ui
                            .add_enabled(
                                can_delete,
                                egui::Button::new(
                                    egui::RichText::new(format!(
                                        "{} ({})",
                                        crate::i18n::t("清理已选 → 回收站", "Clean Selected"),
                                        checked_paths.len()
                                    ))
                                    .color(if can_delete {
                                        Color32::WHITE
                                    } else {
                                        theme::text_muted()
                                    }),
                                )
                                .fill(if can_delete {
                                    theme::accent()
                                } else {
                                    theme::bg_pill()
                                })
                                .corner_radius(CornerRadius::same(6)),
                            )
                            .clicked()
                        {
                            state.confirm_delete = true;
                        }
                    });
                });
            });

        // 中央可滚动分组结果区
        let mut uploaded = 0usize;
        let mut pending = false;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_canvas())
                    .inner_margin(Margin::symmetric(14, 10)),
            )
            .show(vctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("dedup_groups_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if state.groups.is_empty() && !state.scanning {
                            ui.add_space(64.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    egui::RichText::new(crate::i18n::t(
                                        "点击上方「开始扫描」以安全查找相同或相似图片（删除将移入系统回收站）",
                                        "Click Start Scan above to safely find duplicates & similar photos (Recycle Bin)",
                                    ))
                                    .size(13.0)
                                    .color(theme::text_muted()),
                                );
                            });
                            return;
                        }

                        for g in &mut state.groups {
                            match state.filter_tab {
                                DedupFilterTab::Exact if g.kind != GroupKind::Exact => continue,
                                DedupFilterTab::Similar if g.kind != GroupKind::Similar => continue,
                                _ => {}
                            }
                            let all_checked = !g.items.is_empty()
                                && g.items.iter().all(|it| it.checked_for_delete);
                            let stroke_color = if all_checked {
                                Color32::from_rgb(239, 68, 68)
                            } else {
                                theme::border_subtle()
                            };
                            egui::Frame::new()
                                .fill(theme::bg_surface())
                                .stroke(Stroke::new(1.0_f32, stroke_color))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let (badge, color) = match g.kind {
                                            GroupKind::Exact => (
                                                crate::i18n::t("完全相同", "Exact").to_owned(),
                                                Color32::from_rgb(56, 189, 248),
                                            ),
                                            GroupKind::Similar => {
                                                let max_sim = g
                                                    .items
                                                    .iter()
                                                    .map(|i| i.similarity_pct)
                                                    .max()
                                                    .unwrap_or(85);
                                                (
                                                    format!(
                                                        "{} ~{max_sim}%",
                                                        crate::i18n::t("视觉相似", "Similar")
                                                    ),
                                                    Color32::from_rgb(251, 191, 36),
                                                )
                                            }
                                        };
                                        ui.label(
                                            egui::RichText::new(badge)
                                                .size(11.5)
                                                .strong()
                                                .color(color),
                                        );
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "· {} {}",
                                                g.items.len(),
                                                crate::i18n::t("张", "items")
                                            ))
                                            .size(11.5)
                                            .color(theme::text_muted()),
                                        );
                                        if all_checked {
                                            ui.label(
                                                egui::RichText::new(crate::i18n::t(
                                                    "⚠ 不能删光整组，请至少保留 1 张",
                                                    "⚠ Keep at least 1 photo in this group",
                                                ))
                                                .size(11.5)
                                                .color(Color32::from_rgb(248, 113, 113)),
                                            );
                                        }
                                    });
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for item in &mut g.items {
                                            cache.request_thumb(&item.path);
                                            if !thumb_textures.contains_key(&item.path) {
                                                if let Some((w, h, rgba)) =
                                                    cache.get_thumb(&item.path)
                                                {
                                                    if uploaded < 6 {
                                                        let ci =
                                                            egui::ColorImage::from_rgba_unmultiplied(
                                                                [*w as usize, *h as usize],
                                                                rgba,
                                                            );
                                                        let tex = vctx.load_texture(
                                                            format!(
                                                                "thumb:{}",
                                                                item.path.display()
                                                            ),
                                                            ci,
                                                            egui::TextureOptions::LINEAR,
                                                        );
                                                        thumb_textures
                                                            .insert(item.path.clone(), tex);
                                                        uploaded += 1;
                                                    } else {
                                                        pending = true;
                                                    }
                                                }
                                            }
                                            let card_border = if item.checked_for_delete {
                                                Color32::from_rgb(239, 68, 68)
                                            } else if item.recommended_keep {
                                                Color32::from_rgb(34, 197, 94)
                                            } else {
                                                theme::border_subtle()
                                            };
                                            egui::Frame::new()
                                                .fill(theme::bg_canvas())
                                                .stroke(Stroke::new(1.2_f32, card_border))
                                                .corner_radius(CornerRadius::same(6))
                                                .inner_margin(Margin::same(6))
                                                .show(ui, |ui| {
                                                    ui.set_width(146.0);
                                                    ui.vertical(|ui| {
                                                        let (trect, tresp) = ui
                                                            .allocate_exact_size(
                                                                Vec2::new(134.0, 94.0),
                                                                Sense::click(),
                                                            );
                                                        ui.painter().rect_filled(
                                                            trect,
                                                            CornerRadius::same(4),
                                                            theme::card_placeholder(),
                                                        );
                                                        if let Some(tex) =
                                                            thumb_textures.get(&item.path)
                                                        {
                                                            egui::Image::from_texture(tex)
                                                                .fit_to_exact_size(trect.size())
                                                                .corner_radius(CornerRadius::same(
                                                                    4,
                                                                ))
                                                                .paint_at(ui, trect);
                                                        }
                                                        if tresp.clicked() {
                                                            action.open_preview =
                                                                Some(item.path.clone());
                                                        }
                                                        tresp.context_menu(|ui| {
                                                            if ui
                                                                .button(crate::i18n::tr(
                                                                    crate::i18n::Tr::RevealInExplorer,
                                                                ))
                                                                .clicked()
                                                            {
                                                                action.reveal_in_explorer =
                                                                    Some(item.path.clone());
                                                                ui.close_menu();
                                                            }
                                                        });
                                                        ui.horizontal(|ui| {
                                                            if item.recommended_keep {
                                                                ui.label(
                                                                    egui::RichText::new(
                                                                        crate::i18n::t(
                                                                            "推荐保留", "Keep",
                                                                        ),
                                                                    )
                                                                    .size(10.5)
                                                                    .strong()
                                                                    .color(Color32::from_rgb(
                                                                        34, 197, 94,
                                                                    )),
                                                                );
                                                            }
                                                            if item.is_favorite {
                                                                ui.label(
                                                                    egui::RichText::new("★")
                                                                        .size(11.0)
                                                                        .color(Color32::from_rgb(
                                                                            251, 191, 36,
                                                                        )),
                                                                );
                                                            }
                                                        });
                                                        let name = item
                                                            .path
                                                            .file_name()
                                                            .and_then(|n| n.to_str())
                                                            .unwrap_or_default();
                                                        ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(name)
                                                                    .size(11.0),
                                                            )
                                                            .truncate(),
                                                        )
                                                        .on_hover_text(
                                                            item.path.to_string_lossy(),
                                                        );
                                                        if let Some(parent_name) = item
                                                            .path
                                                            .parent()
                                                            .and_then(|p| p.file_name())
                                                            .and_then(|n| n.to_str())
                                                        {
                                                            ui.add(
                                                                egui::Label::new(
                                                                    egui::RichText::new(
                                                                        parent_name,
                                                                    )
                                                                    .size(10.0)
                                                                    .color(theme::text_muted()),
                                                                )
                                                                .truncate(),
                                                            );
                                                        }
                                                        let size_kb = item.file_size as f64 / 1024.0;
                                                        let size_str = if size_kb >= 1024.0 {
                                                            format!("{:.1} MB", size_kb / 1024.0)
                                                        } else {
                                                            format!("{:.0} KB", size_kb)
                                                        };
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "{}×{} · {size_str}",
                                                                item.width, item.height
                                                            ))
                                                            .size(10.0)
                                                            .color(theme::text_muted()),
                                                        );
                                                        ui.checkbox(
                                                            &mut item.checked_for_delete,
                                                            crate::i18n::t("移入回收站", "Delete"),
                                                        );
                                                    });
                                                });
                                        }
                                    });
                                });
                            ui.add_space(8.0);
                        }
                    });
            });

        if pending {
            vctx.request_repaint();
        }
        if close_requested {
            vctx.data_mut(|d| {
                d.remove::<bool>(rounded_id);
                d.remove::<bool>(centered_id);
            });
        }
    });

    if close_requested {
        state.open = false;
    }
    action
}
