use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, Vec2};

use crate::cache::ImageCache;
use crate::config::{GalleryLayout, SearchScope, SortBy};
use crate::scanner;
use crate::ui::icons;
use crate::ui::theme::{self, HoverTipExt};
use crate::win_shell;

struct DirProbeResult {
    dir: PathBuf,
    children: Vec<PathBuf>,
    has_images: bool,
    is_network: bool,
}

/// 内联可展开文件夹树状态（异步后台探测子目录，切换视图零卡顿）：
/// - 从资源管理器右键打开时 capped=true，限定当前文件夹为最高层级
/// - 在主界面内打开时 capped=false，可一直回退至各磁盘根目录
pub struct DirTreeState {
    pub root_dir: Option<PathBuf>,
    pub capped: bool,
    drives: Vec<PathBuf>,
    expanded: HashSet<PathBuf>,
    hidden_dirs: HashSet<PathBuf>,
    children_cache: HashMap<PathBuf, Vec<PathBuf>>,
    has_images_cache: HashMap<PathBuf, bool>,
    is_network_cache: HashMap<PathBuf, bool>,
    inflight: HashSet<PathBuf>,
    probe_tx: crossbeam_channel::Sender<PathBuf>,
    probe_rx: crossbeam_channel::Receiver<DirProbeResult>,
}

impl Default for DirTreeState {
    fn default() -> Self {
        let (probe_tx, rx) = crossbeam_channel::unbounded::<PathBuf>();
        let (tx, probe_rx) = crossbeam_channel::unbounded::<DirProbeResult>();
        for _ in 0..2 {
            let rx = rx.clone();
            let tx = tx.clone();
            std::thread::spawn(move || {
                while let Ok(dir) = rx.recv() {
                    let is_network =
                        win_shell::is_network_path(&dir) || win_shell::dir_has_cloud_images(&dir);
                    let has_images = scanner::dir_has_supported_images(&dir);
                    let children: Vec<PathBuf> = scanner::list_subdirectories(&dir)
                        .into_iter()
                        .filter(|sub| scanner::dir_contains_any_supported_image_recursive(sub))
                        .collect();
                    let _ = tx.send(DirProbeResult {
                        dir,
                        children,
                        has_images,
                        is_network,
                    });
                }
            });
        }
        Self {
            root_dir: None,
            capped: false,
            drives: Vec::new(),
            expanded: HashSet::new(),
            hidden_dirs: HashSet::new(),
            children_cache: HashMap::new(),
            has_images_cache: HashMap::new(),
            is_network_cache: HashMap::new(),
            inflight: HashSet::new(),
            probe_tx,
            probe_rx,
        }
    }
}

impl DirTreeState {
    pub fn set_hidden_dirs(&mut self, dirs: &[PathBuf]) {
        self.hidden_dirs = dirs.iter().cloned().collect();
    }

    pub fn reprobe_dir(&mut self, dir: &Path) {
        self.children_cache.remove(dir);
        self.is_network_cache.remove(dir);
        self.has_images_cache.remove(dir);
        self.inflight.remove(dir);
        self.request_probe(dir);
    }

    pub fn poll_ready(&mut self) -> bool {
        let mut any = false;
        while let Ok(res) = self.probe_rx.try_recv() {
            self.inflight.remove(&res.dir);
            self.children_cache.insert(res.dir.clone(), res.children);
            self.has_images_cache.insert(res.dir.clone(), res.has_images);
            self.is_network_cache.insert(res.dir, res.is_network);
            any = true;
        }
        any
    }

    pub fn set_root(&mut self, dir: PathBuf) {
        self.expanded.clear();
        self.children_cache.clear();
        self.has_images_cache.clear();
        self.is_network_cache.clear();
        self.inflight.clear();
        self.capped = true;
        self.drives.clear();
        self.expanded.insert(dir.clone());
        self.root_dir = Some(dir.clone());
        self.ensure_loaded(&dir);
    }

    pub fn set_uncapped(&mut self, current: &Path) {
        self.expanded.clear();
        self.children_cache.clear();
        self.has_images_cache.clear();
        self.is_network_cache.clear();
        self.inflight.clear();
        self.capped = false;
        self.root_dir = None;
        self.drives = win_shell::list_fixed_drives();

        // 先即时填入祖先链保证 0ms 呈现，再由后台线程异步补全同级目录
        let mut chain = Vec::new();
        let mut cur = Some(current);
        while let Some(p) = cur {
            chain.push(p.to_path_buf());
            cur = p.parent();
        }
        for i in 0..chain.len() {
            let p = &chain[i];
            self.expanded.insert(p.clone());
            if i > 0 {
                self.children_cache.insert(p.clone(), vec![chain[i - 1].clone()]);
            }
            self.request_probe(p);
        }
    }

    pub fn has_any_root(&self) -> bool {
        self.root_dir.is_some() || !self.drives.is_empty()
    }

    pub fn step_selection(&mut self, current: Option<&PathBuf>, delta: isize) -> Option<PathBuf> {
        let nodes = self.flatten_visible();
        if nodes.is_empty() {
            return None;
        }
        let cur = current
            .and_then(|c| nodes.iter().position(|n| &n.path == c))
            .unwrap_or(0) as isize;
        let max_idx = nodes.len() as isize - 1;
        let next = (cur + delta).clamp(0, max_idx) as usize;
        let target = nodes[next].path.clone();
        if current != Some(&target) {
            return Some(target);
        }
        None
    }

    fn request_probe(&mut self, dir: &Path) {
        if self.inflight.contains(dir) {
            return;
        }
        let p = dir.to_path_buf();
        self.inflight.insert(p.clone());
        let _ = self.probe_tx.send(p);
    }

    pub fn ensure_loaded(&mut self, dir: &Path) {
        if !self.children_cache.contains_key(dir) {
            self.request_probe(dir);
        }
    }

    pub fn toggle_expand(&mut self, dir: &Path) {
        if self.expanded.contains(dir) {
            self.expanded.remove(dir);
        } else {
            self.ensure_loaded(dir);
            self.expanded.insert(dir.to_path_buf());
        }
    }

    pub fn expand(&mut self, dir: &Path) {
        self.ensure_loaded(dir);
        self.expanded.insert(dir.to_path_buf());
    }

    fn flatten_visible(&mut self) -> Vec<TreeNode> {
        let mut out = Vec::new();
        if self.capped {
            if let Some(root) = self.root_dir.clone() {
                self.collect_node(&root, 0, Vec::new(), true, &mut out);
            }
        } else {
            let drives: Vec<PathBuf> = self
                .drives
                .iter()
                .filter(|d| !self.hidden_dirs.contains(*d))
                .cloned()
                .collect();
            let len = drives.len();
            for (i, d) in drives.into_iter().enumerate() {
                self.collect_node(&d, 0, Vec::new(), i + 1 == len, &mut out);
            }
        }
        out
    }

    fn collect_node(
        &mut self,
        path: &Path,
        depth: usize,
        ancestors_continue: Vec<bool>,
        is_last: bool,
        out: &mut Vec<TreeNode>,
    ) {
        if self.hidden_dirs.contains(path) {
            return;
        }
        self.ensure_loaded(path);
        let has_images = self.has_images_cache.get(path).copied().unwrap_or(false);
        let is_network = self.is_network_cache.get(path).copied().unwrap_or(false);
        let is_expanded = self.expanded.contains(path);

        out.push(TreeNode {
            path: path.to_path_buf(),
            depth,
            ancestors_continue: ancestors_continue.clone(),
            is_last,
            has_images,
            is_network,
        });

        if !is_expanded {
            return;
        }
        let Some(children) = self.children_cache.get(path).cloned() else {
            return;
        };
        let len = children.len();
        for (i, child) in children.into_iter().enumerate() {
            let mut next_ancestors = ancestors_continue.clone();
            if depth > 0 {
                next_ancestors.push(!is_last);
            }
            self.collect_node(&child, depth + 1, next_ancestors, i + 1 == len, out);
        }
    }
}

struct TreeNode {
    path: PathBuf,
    depth: usize,
    ancestors_continue: Vec<bool>,
    is_last: bool,
    has_images: bool,
    is_network: bool,
}

pub struct BrowserAction {
    pub open_index: Option<usize>,
    pub select_index: Option<usize>,
    pub select_click: Option<(PathBuf, bool, bool)>,
    pub open_new_window: Option<PathBuf>,
    pub copy_image: Option<PathBuf>,
    pub set_wallpaper: Option<PathBuf>,
    pub reveal_in_explorer: Option<PathBuf>,
    pub download_cloud: Option<PathBuf>,
    pub download_cloud_dir: Option<PathBuf>,
    pub ai_vision_single: Option<(PathBuf, usize)>,
    pub ai_vision_batch: Option<(Vec<PathBuf>, usize)>,
    pub ai_vision_dir: Option<(PathBuf, usize)>,
    pub show_properties: Option<PathBuf>,
    pub toggle_favorite: Option<PathBuf>,
    pub delete_path: Option<PathBuf>,
    pub delete_selected: bool,
    pub move_path: Option<PathBuf>,
    pub move_selected: bool,
    pub drag_out_paths: Option<Vec<PathBuf>>,
    pub delete_dir: Option<PathBuf>,
    pub select_dir: Option<PathBuf>,
    pub hide_dir: Option<PathBuf>,
    pub exit_embedded: bool,
    pub switch_to_timeline: bool,
    pub refresh_dir: bool,
    pub sort_changed: bool,
    pub toggle_info: bool,
    pub toggle_edit: bool,
    pub pick_folder: bool,
    pub config_changed: bool,
}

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
pub fn show_browser(
    parent_ui: &mut egui::Ui,
    ctx: &egui::Context,
    current_dir: Option<&PathBuf>,
    dir_tree: &mut DirTreeState,
    files: &[PathBuf],
    current_index: usize,
    selected_paths: &HashSet<PathBuf>,
    favorites: &HashSet<PathBuf>,
    favorites_only: &mut bool,
    downloading_files: &HashMap<PathBuf, f32>,
    downloading_dirs: &HashSet<PathBuf>,
    search_query: &mut String,
    search_scope: &mut SearchScope,
    focus_search: &mut bool,
    search_reasons: &HashMap<PathBuf, String>,
    ai_providers: &[(usize, String)],
    layout: &mut GalleryLayout,
    sort_by: &mut SortBy,
    thumb_size: &mut f32,
    show_dir_tree: &mut bool,
    show_info: bool,
    edit_active: bool,
    embedded_viewer: bool,
    cache: &mut ImageCache,
    thumb_textures: &mut HashMap<PathBuf, egui::TextureHandle>,
    render_embedded: impl FnOnce(
        &mut egui::Ui,
        &mut ImageCache,
        &mut HashMap<PathBuf, egui::TextureHandle>,
    ),
) -> BrowserAction {
    let mut action = BrowserAction {
        open_index: None,
        select_index: None,
        select_click: None,
        open_new_window: None,
        copy_image: None,
        set_wallpaper: None,
        reveal_in_explorer: None,
        download_cloud: None,
        download_cloud_dir: None,
        ai_vision_single: None,
        ai_vision_batch: None,
        ai_vision_dir: None,
        show_properties: None,
        toggle_favorite: None,
        delete_path: None,
        delete_selected: false,
        move_path: None,
        move_selected: false,
        drag_out_paths: None,
        delete_dir: None,
        select_dir: None,
        hide_dir: None,
        exit_embedded: false,
        switch_to_timeline: false,
        refresh_dir: false,
        sort_changed: false,
        toggle_info: false,
        toggle_edit: false,
        pick_folder: false,
        config_changed: false,
    };

    // 左侧可调节内联文件夹树（带展开/收起丝滑动画）
    let sidebar_anim = ctx.animate_value_with_time(
        egui::Id::new("rupic_browser_sidebar_anim"),
        if *show_dir_tree && dir_tree.has_any_root() {
            1.0_f32
        } else {
            0.0_f32
        },
        0.20,
    );
    if sidebar_anim > 0.02 && dir_tree.has_any_root() {
        let nodes = dir_tree.flatten_visible();
        let eased = 1.0 - (1.0 - sidebar_anim).powi(3);
        let mut panel = egui::SidePanel::left("rupic_dir_tree").frame(
            egui::Frame::new()
                .fill(theme::bg_surface())
                .inner_margin(Margin::symmetric(8, 8)),
        );
        panel = if sidebar_anim < 0.99 {
            panel
                .resizable(false)
                .min_width(0.0)
                .exact_width((210.0 * eased).max(1.0))
        } else {
            panel
                .resizable(true)
                .default_width(210.0)
                .width_range(130.0..=380.0)
        };
        panel.show_inside(parent_ui, |ui| {
            let clip_rect = ui.max_rect();
            ui.set_clip_rect(clip_rect);
            if sidebar_anim < 0.99 {
                ui.set_min_width(194.0);
            }
                ui.horizontal(|ui| {
                    let view_resp = icons::view_mode_selector_button(ui, false)
                        .on_hover_tip(crate::i18n::t("切换视图", "Switch View"));
                    let view_popup = ui.make_persistent_id("rupic_br_side_view_popup");
                    if view_resp.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(view_popup));
                    }
                    egui::popup_below_widget(
                        ui,
                        view_popup,
                        &view_resp,
                        egui::PopupCloseBehavior::CloseOnClick,
                        |ui| {
                            ui.set_min_width(110.0);
                            if ui.selectable_label(false, crate::i18n::tr(crate::i18n::Tr::Timeline)).clicked() {
                                action.switch_to_timeline = true;
                            }
                            let _ = ui.selectable_label(true, crate::i18n::tr(crate::i18n::Tr::Folders));
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icons::sidebar_toggle_button(ui, false)
                            .on_hover_tip(crate::i18n::t("收起文件夹树", "Collapse Tree"))
                            .clicked()
                        {
                            *show_dir_tree = false;
                            action.config_changed = true;
                        }
                    });
                });
                ui.add_space(4.0);

                // 右侧竖向分割线
                let r = ui.max_rect();
                ui.painter().line_segment(
                    [
                        Pos2::new(r.right() + 8.0, r.top() - 8.0),
                        Pos2::new(r.right() + 8.0, r.bottom() + 8.0),
                    ],
                    Stroke::new(1.0_f32, theme::border_subtle()),
                );

                let line_color = theme::tree_line_color();
                let line_stroke = Stroke::new(1.1_f32, line_color);
                let indent_step = 16.0_f32;
                let row_h = 26.0_f32;

                egui::ScrollArea::vertical()
                    .id_salt("dir_tree_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                        for node in nodes {
                            let depth = node.depth;
                            let is_current = current_dir.is_some_and(|d| d == &node.path);

                            let (row_rect, resp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), row_h),
                                Sense::click(),
                            );

                            // 高亮当前选中文件夹（跟随系统主题色）
                            if is_current {
                                ui.painter().rect_filled(
                                    row_rect,
                                    CornerRadius::same(6),
                                    theme::accent_bg(),
                                );
                                ui.painter().rect_filled(
                                    Rect::from_min_size(
                                        Pos2::new(row_rect.left() + 1.0, row_rect.top() + 5.0),
                                        Vec2::new(2.5, row_h - 10.0),
                                    ),
                                    CornerRadius::same(2),
                                    theme::accent(),
                                );
                            } else if resp.hovered() {
                                ui.painter().rect_filled(
                                    row_rect,
                                    CornerRadius::same(6),
                                    theme::bg_pill_hover(),
                                );
                            }

                            let p = ui.painter();
                            let base_x = row_rect.left() + 8.0;
                            let cy = row_rect.center().y;

                            // 绘制各级竖向主干线与圆弧拐角连接线
                            for (lvl, &cont) in node.ancestors_continue.iter().enumerate() {
                                if cont {
                                    let x = base_x + lvl as f32 * indent_step + 4.0;
                                    p.line_segment(
                                        [Pos2::new(x, row_rect.top() - 2.0), Pos2::new(x, row_rect.bottom() + 2.0)],
                                        line_stroke,
                                    );
                                }
                            }
                            if depth > 0 {
                                let vx = base_x + (depth - 1) as f32 * indent_step + 4.0;
                                let hx_end = vx + 10.0;
                                let curve_r = 5.0_f32;
                                // 竖线连接到拐角起点
                                p.line_segment(
                                    [Pos2::new(vx, row_rect.top() - 2.0), Pos2::new(vx, cy - curve_r)],
                                    line_stroke,
                                );
                                // 若不是最后一个子节点，继续向下延伸竖线
                                if !node.is_last {
                                    p.line_segment(
                                        [Pos2::new(vx, cy - curve_r), Pos2::new(vx, row_rect.bottom() + 2.0)],
                                        line_stroke,
                                    );
                                }
                                // 圆滑曲线弯折（二次贝塞尔曲线）
                                let bezier = egui::epaint::QuadraticBezierShape::from_points_stroke(
                                    [
                                        Pos2::new(vx, cy - curve_r),
                                        Pos2::new(vx, cy),
                                        Pos2::new(vx + curve_r, cy),
                                    ],
                                    false,
                                    Color32::TRANSPARENT,
                                    line_stroke,
                                );
                                p.add(bezier);
                                // 水平短线接到图标前
                                p.line_segment(
                                    [Pos2::new(vx + curve_r, cy), Pos2::new(hx_end, cy)],
                                    line_stroke,
                                );
                            }

                            // 文件夹图标（浅色主题=Windows黄色，深色主题=白色；网络=云朵）
                            let icon_x = base_x + depth as f32 * indent_step + 9.0;
                            let icon_color = if node.is_network {
                                theme::text_primary()
                            } else {
                                theme::folder_icon_color()
                            };
                            icons::paint_folder_icon(
                                p,
                                Pos2::new(icon_x, cy),
                                node.has_images,
                                node.is_network,
                                icon_color,
                            );
                            if downloading_dirs.contains(&node.path) {
                                let t = ctx.input(|i| i.time);
                                let pulse = ((t * 6.0).sin() * 0.5 + 0.5) as f32;
                                let alpha = (110.0 + pulse * 145.0).round() as u8;
                                p.circle_filled(
                                    Pos2::new(icon_x + 5.6, cy + 3.8),
                                    2.5,
                                    Color32::from_rgba_unmultiplied(34, 197, 94, alpha),
                                );
                                ctx.request_repaint();
                            }

                            // 居左文件夹名称
                            let name = node
                                .path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or_else(|| node.path.to_str().unwrap_or(crate::i18n::t("文件夹", "Folder")));
                            let text_x = icon_x + 11.0;
                            let text_rect = Rect::from_min_max(
                                Pos2::new(text_x, row_rect.top()),
                                Pos2::new(row_rect.right() - 4.0, row_rect.bottom()),
                            );
                            p.with_clip_rect(text_rect).text(
                                Pos2::new(text_x, cy),
                                egui::Align2::LEFT_CENTER,
                                name,
                                egui::FontId::proportional(12.0),
                                if is_current {
                                    Color32::WHITE
                                } else {
                                    theme::text_primary()
                                },
                            );

                            if resp.clicked() {
                                if is_current {
                                    dir_tree.toggle_expand(&node.path);
                                } else {
                                    dir_tree.expand(&node.path);
                                    action.select_dir = Some(node.path.clone());
                                }
                            }
                            resp.context_menu(|ui| {
                                ui.set_min_width(152.0);
                                if ui.button(crate::i18n::t("复制文件夹路径", "Copy Folder Path")).clicked() {
                                    ctx.copy_text(node.path.to_string_lossy().into_owned());
                                    ui.close_menu();
                                }
                                if ui.button(crate::i18n::tr(crate::i18n::Tr::RevealInExplorer)).clicked() {
                                    action.reveal_in_explorer = Some(node.path.clone());
                                    ui.close_menu();
                                }
                                if node.is_network && ui.button(crate::i18n::t("从云端下载此文件夹", "Download Folder")).clicked() {
                                    action.download_cloud_dir = Some(node.path.clone());
                                    ui.close_menu();
                                }
                                if ai_providers.len() == 1 {
                                    let (idx, ref name) = ai_providers[0];
                                    if ui.button(format!("{}: {name}", crate::i18n::tr(crate::i18n::Tr::CallAiBatch))).clicked() {
                                        action.ai_vision_dir = Some((node.path.clone(), idx));
                                        ui.close_menu();
                                    }
                                } else if ai_providers.len() > 1 {
                                    ui.menu_button(crate::i18n::tr(crate::i18n::Tr::CallAiBatch), |ui| {
                                        for (idx, name) in ai_providers {
                                            if ui.button(name).clicked() {
                                                action.ai_vision_dir =
                                                    Some((node.path.clone(), *idx));
                                                ui.close_menu();
                                            }
                                        }
                                    });
                                }
                                ui.separator();
                                if ui.button(crate::i18n::tr(crate::i18n::Tr::HideFolder)).clicked() {
                                    action.hide_dir = Some(node.path.clone());
                                    ui.close_menu();
                                }
                                if node.path.parent().is_some()
                                    && ui
                                        .button(crate::i18n::t(
                                            "删除文件夹（移入回收站）",
                                            "Delete Folder (Recycle Bin)",
                                        ))
                                        .clicked()
                                {
                                    action.delete_dir = Some(node.path.clone());
                                    ui.close_menu();
                                }
                            });
                        }
                    });
            });
    }

    // 顶部工具条（侧栏收起时的展开按钮 + 单图标下拉布局切换 + 含子文件夹；已移除滑条）
    egui::TopBottomPanel::top("rupic_browser_toolbar")
        .frame(
            egui::Frame::new()
                .fill(theme::bg_surface())
                .inner_margin(Margin::symmetric(12, 6)),
        )
        .show_inside(parent_ui, |ui| {
            ui.horizontal(|ui| {
                if !*show_dir_tree {
                    if icons::sidebar_toggle_button(ui, false)
                        .on_hover_tip(crate::i18n::t("展开文件夹树", "Expand Tree"))
                        .clicked()
                    {
                        *show_dir_tree = true;
                        action.config_changed = true;
                    }
                    ui.add_space(6.0);
                }

                if embedded_viewer {
                    if theme::pill_button(ui, crate::i18n::tr(crate::i18n::Tr::BackToLibrary), false)
                        .on_hover_tip(crate::i18n::t("返回文件夹图库 (Esc / Backspace)", "Back to folder (Esc / Backspace)"))
                        .clicked()
                    {
                        action.exit_embedded = true;
                    }
                } else if let Some(dir) = current_dir {
                    let max_w = (ui.available_width() - 280.0).max(80.0);
                    let mut segs: Vec<(String, PathBuf)> = Vec::new();
                    let mut acc = PathBuf::new();
                    for comp in dir.components() {
                        acc.push(comp.as_os_str());
                        let label = comp
                            .as_os_str()
                            .to_string_lossy()
                            .trim_end_matches(['\\', '/'])
                            .to_owned();
                        if !label.is_empty() {
                            segs.push((label, acc.clone()));
                        }
                    }
                    ui.allocate_ui(Vec2::new(max_w, 24.0), |ui| {
                        ui.set_max_width(max_w);
                        egui::ScrollArea::horizontal()
                            .id_salt("rupic_dir_breadcrumb_scroll")
                            .scroll_bar_visibility(
                                egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                            )
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    for (idx, (label, seg_path)) in segs.iter().enumerate() {
                                        if idx > 0 {
                                            ui.label(
                                                egui::RichText::new("/")
                                                    .size(12.0)
                                                    .color(theme::text_muted()),
                                            );
                                        }
                                        let is_last = idx + 1 == segs.len();
                                        let r = ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(label)
                                                    .size(12.0)
                                                    .color(if is_last {
                                                        theme::text_primary()
                                                    } else {
                                                        theme::text_muted()
                                                    }),
                                            )
                                            .selectable(false)
                                            .sense(Sense::click()),
                                        );
                                        if r.hovered() && !is_last {
                                            ui.ctx()
                                                .set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if r.clicked() && !is_last {
                                            action.select_dir = Some(seg_path.clone());
                                        }
                                    }
                                });
                            });
                    });
                }

                // 右侧：大图模式下显示 [编辑] [信息]；图库模式下显示 [↻] [布局]
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if embedded_viewer {
                        if icons::info_button(ui, show_info)
                            .on_hover_tip(crate::i18n::t("图片信息 (I)", "Image Info (I)"))
                            .clicked()
                        {
                            action.toggle_info = true;
                        }
                        if icons::edit_button(ui, edit_active)
                            .on_hover_tip(crate::i18n::t("编辑图片", "Edit Image"))
                            .clicked()
                        {
                            action.toggle_edit = true;
                        }
                    } else {
                        if icons::star_filter_button(ui, *favorites_only)
                            .on_hover_tip(crate::i18n::t("仅看收藏", "Favorites Only"))
                            .clicked()
                        {
                            *favorites_only = !*favorites_only;
                        }
                        let layout_resp = icons::layout_selector_button(ui, *layout)
                            .on_hover_tip(crate::i18n::t("切换布局", "Switch Layout"));
                        let popup_id = ui.make_persistent_id("rupic_layout_popup");
                        if layout_resp.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(popup_id));
                        }
                        egui::popup_below_widget(
                            ui,
                            popup_id,
                            &layout_resp,
                            egui::PopupCloseBehavior::CloseOnClick,
                            |ui| {
                                ui.set_min_width(110.0);
                                if ui
                                    .selectable_label(*layout == GalleryLayout::Grid, crate::i18n::tr(crate::i18n::Tr::Grid))
                                    .clicked()
                                {
                                    *layout = GalleryLayout::Grid;
                                    action.config_changed = true;
                                }
                                if ui
                                    .selectable_label(*layout == GalleryLayout::Masonry, crate::i18n::tr(crate::i18n::Tr::Masonry))
                                    .clicked()
                                {
                                    *layout = GalleryLayout::Masonry;
                                    action.config_changed = true;
                                }
                            },
                        );

                        ui.add_space(4.0);
                        let sort_resp =
                            icons::sort_selector_button(ui).on_hover_tip(crate::i18n::t("排序方式", "Sort by"));
                        let sort_popup = ui.make_persistent_id("rupic_sort_popup");
                        if sort_resp.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(sort_popup));
                        }
                        egui::popup_below_widget(
                            ui,
                            sort_popup,
                            &sort_resp,
                            egui::PopupCloseBehavior::CloseOnClick,
                            |ui| {
                                ui.set_min_width(136.0);
                                let opts = [
                                    (SortBy::NameAsc, crate::i18n::t("名称 (A → Z)", "Name (A → Z)")),
                                    (SortBy::NameDesc, crate::i18n::t("名称 (Z → A)", "Name (Z → A)")),
                                    (SortBy::DateDesc, crate::i18n::t("修改时间 (新 → 旧)", "Modified (Newest)")),
                                    (SortBy::DateAsc, crate::i18n::t("修改时间 (旧 → 新)", "Modified (Oldest)")),
                                    (SortBy::SizeDesc, crate::i18n::t("文件大小 (大 → 小)", "Size (Largest)")),
                                    (SortBy::SizeAsc, crate::i18n::t("文件大小 (小 → 大)", "Size (Smallest)")),
                                ];
                                for (val, label) in opts {
                                    if ui.selectable_label(*sort_by == val, label).clicked()
                                        && *sort_by != val
                                    {
                                        *sort_by = val;
                                        action.sort_changed = true;
                                        action.config_changed = true;
                                    }
                                }
                            },
                        );

                        ui.add_space(4.0);
                        let scope_resp = icons::search_scope_button(ui).on_hover_tip(
                            if *search_scope == SearchScope::CurrentFolder {
                                crate::i18n::t("搜索范围：当前文件夹", "Scope: Current folder")
                            } else {
                                crate::i18n::t("搜索范围：整个图库", "Scope: Whole library")
                            },
                        );
                        let scope_popup = ui.make_persistent_id("rupic_br_search_scope_popup");
                        if scope_resp.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(scope_popup));
                        }
                        egui::popup_below_widget(
                            ui,
                            scope_popup,
                            &scope_resp,
                            egui::PopupCloseBehavior::CloseOnClick,
                            |ui| {
                                ui.set_min_width(116.0);
                                if ui
                                    .selectable_label(
                                        *search_scope == SearchScope::CurrentFolder,
                                        crate::i18n::t("当前文件夹", "Current Folder"),
                                    )
                                    .clicked()
                                {
                                    *search_scope = SearchScope::CurrentFolder;
                                }
                                if ui
                                    .selectable_label(
                                        *search_scope == SearchScope::WholeLibrary,
                                        crate::i18n::t("整个图库", "Whole Library"),
                                    )
                                    .clicked()
                                {
                                    *search_scope = SearchScope::WholeLibrary;
                                }
                            },
                        );
                        if !search_query.is_empty() && ui.small_button("×").on_hover_tip(crate::i18n::t("清除搜索", "Clear")).clicked() {
                            search_query.clear();
                        }
                        let hint = if *search_scope == SearchScope::CurrentFolder {
                            crate::i18n::t("搜当前文件夹", "Search folder")
                        } else {
                            crate::i18n::t("搜整个图库", "Search library")
                        };
                        let search_resp = ui.add(
                            egui::TextEdit::singleline(search_query)
                                .id(egui::Id::new("rupic_search_box"))
                                .desired_width(126.0)
                                .hint_text(hint),
                        );
                        if *focus_search {
                            search_resp.request_focus();
                            *focus_search = false;
                        }
                    }
                });
            });

            let r = ui.max_rect();
            ui.painter().line_segment(
                [
                    Pos2::new(r.left() - 12.0, r.bottom() + 6.0),
                    Pos2::new(r.right() + 12.0, r.bottom() + 6.0),
                ],
                Stroke::new(1.0_f32, theme::border_subtle()),
            );
        });

    // 主图库画布 / 内嵌大图画布（占满右下角整栏，不含缩略图底栏）
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::bg_canvas())
                .inner_margin(if embedded_viewer {
                    Margin::ZERO
                } else {
                    Margin::symmetric(12, 10)
                }),
        )
        .show_inside(parent_ui, |ui| {
            if embedded_viewer {
                render_embedded(ui, cache, thumb_textures);
                return;
            }

            // 保留 Ctrl + 滚轮无极调整缩略图密度
            if ui.ui_contains_pointer() && ctx.input(|i| i.modifiers.ctrl) {
                let sy = ctx.input(|i| i.raw_scroll_delta.y);
                if sy.abs() > 0.01 {
                    let next = (*thumb_size + sy * 0.25).clamp(110.0, 300.0);
                    if (next - *thumb_size).abs() > 0.1 {
                        *thumb_size = next;
                        action.config_changed = true;
                    }
                }
            }

            if files.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.36);
                    ui.label(
                        egui::RichText::new(if current_dir.is_none() {
                            crate::i18n::t("尚未打开文件夹", "No folder opened")
                        } else {
                            crate::i18n::t(
                                "当前文件夹没有直接包含支持的图片",
                                "No supported images directly in this folder",
                            )
                        })
                        .size(14.0)
                        .color(theme::text_muted()),
                    );
                    if current_dir.is_some() {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(crate::i18n::t(
                                "若图片位于子文件夹内，可在「设置 → 常规 → 文件夹与侧栏」中开启「包含子文件夹」",
                                "If images are in subfolders, enable 'Include subfolders' in Settings → General → Folders & Sidebar",
                            ))
                            .size(11.5)
                            .color(theme::text_muted()),
                        );
                    }
                    if current_dir.is_none() {
                        ui.add_space(12.0);
                        if theme::pill_button(ui, crate::i18n::t("  打开文件夹  ", "  Open Folder  "), true).clicked() {
                            action.pick_folder = true;
                        }
                    }
                });
                return;
            }

            let mut uploaded_this_frame = 0usize;
            let max_uploads = 8usize;
            let mut pending_uploads = false;

            let spacing = 10.0_f32;
            let avail_w = ui.available_width().max(120.0);
            let cols = ((avail_w + spacing) / (*thumb_size + spacing))
                .floor()
                .max(1.0) as usize;
            let card_w = (avail_w - spacing * (cols as f32 - 1.0)) / cols as f32;

            if *layout == GalleryLayout::Masonry {
                for p in files.iter().take(2000) {
                    cache.request_dimensions(p);
                }
            }

            egui::ScrollArea::vertical()
                .id_salt("rupic_gallery_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let clip = ui.clip_rect();
                    let placements = match *layout {
                        GalleryLayout::Grid => {
                            let card_h = card_w * 0.72;
                            let rows = files.len().div_ceil(cols);
                            let total_h =
                                rows as f32 * card_h + rows.saturating_sub(1) as f32 * spacing;
                            let (canvas_rect, _) =
                                ui.allocate_exact_size(Vec2::new(avail_w, total_h), Sense::hover());

                            let first_row = ((clip.top() - canvas_rect.top()) / (card_h + spacing))
                                .floor()
                                .max(0.0) as usize;
                            let last_row =
                                ((clip.bottom() - canvas_rect.top()) / (card_h + spacing))
                                    .ceil()
                                    .max(0.0) as usize;
                            let start_idx = first_row * cols;
                            let end_idx = ((last_row + 1) * cols).min(files.len());

                            let mut vis = Vec::with_capacity(end_idx.saturating_sub(start_idx));
                            for idx in start_idx..end_idx {
                                let r = idx / cols;
                                let c = idx % cols;
                                let x = c as f32 * (card_w + spacing);
                                let y = r as f32 * (card_h + spacing);
                                vis.push((
                                    idx,
                                    Rect::from_min_size(
                                        canvas_rect.min + Vec2::new(x, y),
                                        Vec2::new(card_w, card_h),
                                    ),
                                ));
                            }
                            vis
                        }
                        GalleryLayout::Masonry => {
                            let mut col_heights = vec![0.0_f32; cols];
                            let mut rects = Vec::with_capacity(files.len());
                            for path in files {
                                let (col_idx, &col_y) = col_heights
                                    .iter()
                                    .enumerate()
                                    .min_by(|a, b| {
                                        a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal)
                                    })
                                    .unwrap();
                                let aspect = cache
                                    .get_dimensions(path)
                                    .map(|(w, h)| (h as f32 / w as f32).clamp(0.45, 2.2))
                                    .unwrap_or(0.75);
                                let card_h = (card_w * aspect).round();
                                let x = col_idx as f32 * (card_w + spacing);
                                rects.push((x, col_y, card_h));
                                col_heights[col_idx] = col_y + card_h + spacing;
                            }
                            let total_h = col_heights.into_iter().fold(0.0_f32, f32::max).max(1.0);
                            let (canvas_rect, _) =
                                ui.allocate_exact_size(Vec2::new(avail_w, total_h), Sense::hover());

                            let mut vis = Vec::new();
                            for (idx, (x, y, h)) in rects.into_iter().enumerate() {
                                let rect = Rect::from_min_size(
                                    canvas_rect.min + Vec2::new(x, y),
                                    Vec2::new(card_w, h),
                                );
                                if rect.bottom() >= clip.top() - 120.0
                                    && rect.top() <= clip.bottom() + 120.0
                                {
                                    vis.push((idx, rect));
                                }
                            }
                            vis
                        }
                    };

                    for (idx, rect) in placements {
                        let path = &files[idx];
                        let is_selected = idx == current_index || selected_paths.contains(path);
                        let resp = ui.interact(
                            rect,
                            egui::Id::new(("gallery_card", idx)),
                            Sense::click_and_drag(),
                        );
                        if resp.dragged_by(egui::PointerButton::Primary) {
                            let drag_dist = ctx.input(|i| {
                                match (i.pointer.press_origin(), i.pointer.latest_pos()) {
                                    (Some(a), Some(b)) => a.distance(b),
                                    _ => 0.0,
                                }
                            });
                            if drag_dist > 10.0 {
                                let paths = if selected_paths.contains(path) && selected_paths.len() > 1 {
                                    selected_paths.iter().cloned().collect()
                                } else {
                                    vec![path.clone()]
                                };
                                action.drag_out_paths = Some(paths);
                            }
                        }

                        cache.request_thumb(path);
                        if !thumb_textures.contains_key(path) {
                            if let Some((w, h, rgba)) = cache.get_thumb(path) {
                                if uploaded_this_frame < max_uploads {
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

                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(8), theme::card_placeholder());

                        if let Some(tex) = thumb_textures.get(path) {
                            let uv = match *layout {
                                GalleryLayout::Grid => cover_uv(tex.size_vec2(), rect.size()),
                                GalleryLayout::Masonry => {
                                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0))
                                }
                            };
                            egui::Image::from_texture(tex)
                                .uv(uv)
                                .corner_radius(CornerRadius::same(8))
                                .paint_at(ui, rect);
                        } else {
                            let ext = path
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("IMG")
                                .to_uppercase();
                            ui.painter().text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                ext,
                                egui::FontId::proportional(11.0),
                                theme::text_muted(),
                            );
                        }

                        if resp.hovered() {
                            let label_h = 24.0_f32;
                            let bar = Rect::from_min_max(
                                Pos2::new(rect.left(), rect.bottom() - label_h),
                                rect.max,
                            );
                            ui.painter().rect_filled(
                                bar,
                                CornerRadius {
                                    nw: 0,
                                    ne: 0,
                                    sw: 8,
                                    se: 8,
                                },
                                Color32::from_rgba_unmultiplied(12, 12, 16, 195),
                            );
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or_default();
                            ui.painter()
                                .with_clip_rect(bar.shrink2(Vec2::new(6.0, 0.0)))
                                .text(
                                    bar.left_center() + Vec2::new(6.0, 0.0),
                                    egui::Align2::LEFT_CENTER,
                                    name,
                                    egui::FontId::proportional(11.0),
                                    theme::text_primary(),
                                );
                        }

                        if is_selected {
                            ui.painter().rect_stroke(
                                rect,
                                CornerRadius::same(8),
                                Stroke::new(2.0_f32, theme::accent()),
                                egui::StrokeKind::Inside,
                            );
                        } else if resp.hovered() {
                            ui.painter().rect_stroke(
                                rect,
                                CornerRadius::same(8),
                                Stroke::new(
                                    1.0_f32,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 70),
                                ),
                                egui::StrokeKind::Inside,
                            );
                        }

                        if win_shell::is_cloud_placeholder(path) {
                            icons::paint_cloud_badge(
                                ui.painter(),
                                Pos2::new(rect.right(), rect.top()),
                            );
                        }
                        if favorites.contains(path) {
                            icons::paint_star_badge(ui.painter(), rect.left_top());
                        }
                        if let Some(&prog) = downloading_files.get(path) {
                            let h = 4.0_f32;
                            let track = Rect::from_min_max(
                                Pos2::new(rect.left() + 4.0, rect.bottom() - h - 4.0),
                                Pos2::new(rect.right() - 4.0, rect.bottom() - 4.0),
                            );
                            ui.painter().rect_filled(
                                track,
                                CornerRadius::same(2),
                                Color32::from_rgba_unmultiplied(0, 0, 0, 170),
                            );
                            let fill_w = (track.width() * prog.clamp(0.08, 1.0)).max(4.0);
                            let fill_r = Rect::from_min_size(track.min, Vec2::new(fill_w, h));
                            ui.painter().rect_filled(
                                fill_r,
                                CornerRadius::same(2),
                                Color32::from_rgb(34, 197, 94),
                            );
                            ctx.request_repaint();
                        }
                        let resp = if let Some(reason) = search_reasons.get(path) {
                            resp.on_hover_tip(reason.as_str())
                        } else {
                            resp
                        };
                        if resp.double_clicked() {
                            action.open_index = Some(idx);
                        } else if resp.clicked() {
                            let (ctrl, shift) = ctx.input(|i| (i.modifiers.ctrl, i.modifiers.shift));
                            action.select_index = Some(idx);
                            action.select_click = Some((path.clone(), ctrl, shift));
                        }
                        let is_cloud = win_shell::is_cloud_placeholder(path);
                        let is_multi = selected_paths.len() > 1 && selected_paths.contains(path);
                        resp.context_menu(|ui| {
                            ui.set_min_width(160.0);
                            if is_multi {
                                if ui.button(format!("{} ({})", crate::i18n::tr(crate::i18n::Tr::CopyImagePath), selected_paths.len())).clicked() {
                                    let joined = files
                                        .iter()
                                        .filter(|p| selected_paths.contains(*p))
                                        .map(|p| p.to_string_lossy().into_owned())
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    ctx.copy_text(joined);
                                    ui.close_menu();
                                }
                                if ui.button(format!("{} ({})", crate::i18n::tr(crate::i18n::Tr::DeleteToRecycle), selected_paths.len())).clicked() {
                                    action.delete_selected = true;
                                    ui.close_menu();
                                }
                                if ai_providers.len() == 1 {
                                    let (idx, ref name) = ai_providers[0];
                                    if ui
                                        .button(format!(
                                            "{}: {name} ({})", crate::i18n::tr(crate::i18n::Tr::CallAiBatch),
                                            selected_paths.len()
                                        ))
                                        .clicked()
                                    {
                                        let batch: Vec<PathBuf> = files
                                            .iter()
                                            .filter(|p| selected_paths.contains(*p))
                                            .cloned()
                                            .collect();
                                        action.ai_vision_batch = Some((batch, idx));
                                        ui.close_menu();
                                    }
                                } else if ai_providers.len() > 1 {
                                    ui.menu_button(
                                        format!("{} ({})", crate::i18n::tr(crate::i18n::Tr::CallAiBatch), selected_paths.len()),
                                        |ui| {
                                            for (idx, name) in ai_providers {
                                                if ui.button(name).clicked() {
                                                    let batch: Vec<PathBuf> = files
                                                        .iter()
                                                        .filter(|p| selected_paths.contains(*p))
                                                        .cloned()
                                                        .collect();
                                                    action.ai_vision_batch = Some((batch, *idx));
                                                    ui.close_menu();
                                                }
                                            }
                                        },
                                    );
                                }
                                ui.separator();
                            }
                            if ui.button(crate::i18n::tr(crate::i18n::Tr::OpenNewWindow)).clicked() {
                                action.open_new_window = Some(path.clone());
                                ui.close_menu();
                            }
                            if ui.button(crate::i18n::tr(crate::i18n::Tr::CopyImage)).clicked() {
                                action.copy_image = Some(path.clone());
                                ui.close_menu();
                            }
                            if ui.button(crate::i18n::tr(crate::i18n::Tr::CopyImagePath)).clicked() {
                                ctx.copy_text(path.to_string_lossy().into_owned());
                                ui.close_menu();
                            }
                            if ui.button(crate::i18n::tr(crate::i18n::Tr::RevealInExplorer)).clicked() {
                                action.reveal_in_explorer = Some(path.clone());
                                ui.close_menu();
                            }
                            if is_cloud && ui.button(crate::i18n::tr(crate::i18n::Tr::DownloadCloud)).clicked() {
                                action.download_cloud = Some(path.clone());
                                ui.close_menu();
                            }
                            if ui.button(crate::i18n::tr(crate::i18n::Tr::SetWallpaper)).clicked() {
                                action.set_wallpaper = Some(path.clone());
                                ui.close_menu();
                            }
                            let is_fav = favorites.contains(path);
                            let fav_label = if is_fav {
                                crate::i18n::t("取消收藏", "Remove from Favorites")
                            } else {
                                crate::i18n::t("加入收藏", "Add to Favorites")
                            };
                            if ui.button(fav_label).clicked() {
                                action.toggle_favorite = Some(path.clone());
                                ui.close_menu();
                            }
                            if ai_providers.len() == 1 {
                                let (idx, ref name) = ai_providers[0];
                                if ui.button(format!("{}: {name}", crate::i18n::tr(crate::i18n::Tr::CallAiModel))).clicked() {
                                    action.ai_vision_single = Some((path.clone(), idx));
                                    ui.close_menu();
                                }
                            } else if ai_providers.len() > 1 {
                                ui.menu_button(crate::i18n::tr(crate::i18n::Tr::CallAiModel), |ui| {
                                    for (idx, name) in ai_providers {
                                        if ui.button(name).clicked() {
                                            action.ai_vision_single = Some((path.clone(), *idx));
                                            ui.close_menu();
                                        }
                                    }
                                });
                            }
                            if ui.button(crate::i18n::tr(crate::i18n::Tr::Properties)).clicked() {
                                action.show_properties = Some(path.clone());
                                ui.close_menu();
                            }
                            if selected_paths.contains(path) && selected_paths.len() > 1 {
                                if ui
                                    .button(format!(
                                        "{} ({})",
                                        crate::i18n::t("移动已选到文件夹...", "Move Selected to Folder..."),
                                        selected_paths.len()
                                    ))
                                    .clicked()
                                {
                                    action.move_selected = true;
                                    ui.close_menu();
                                }
                            } else if ui
                                .button(crate::i18n::t("移动到文件夹...", "Move to Folder..."))
                                .clicked()
                            {
                                action.move_path = Some(path.clone());
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button(crate::i18n::tr(crate::i18n::Tr::DeleteToRecycle)).clicked() {
                                action.delete_path = Some(path.clone());
                                ui.close_menu();
                            }
                        });
                    }
                });

            if pending_uploads {
                ctx.request_repaint();
            }
        });

    action
}
