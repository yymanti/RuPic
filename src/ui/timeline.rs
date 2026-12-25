use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, Vec2};

use crate::cache::ImageCache;
use crate::config::{GalleryLayout, SearchScope};
use crate::device_scanner::DeviceScanner;
use crate::library_db::PhotoRecord;
use crate::ui::icons;
use crate::ui::theme::{self, HoverTipExt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeFilter {
    All,
    Year(i32),
    Month(i32, u32),
    Day(i32, u32, u32),
}

impl Default for TimeFilter {
    fn default() -> Self {
        Self::All
    }
}

#[derive(Default)]
pub struct TimeTreeState {
    pub selected: TimeFilter,
    pub locked_filter: Option<TimeFilter>,
    pub scroll_to_target: Option<TimeFilter>,
    pub visible_day_label: String,
    pub visible_ymd: Option<(i32, u32, u32)>,
    pub visible_filters: Vec<TimeFilter>,
    expanded_years: HashSet<i32>,
    expanded_months: HashSet<(i32, u32)>,
}

impl TimeTreeState {
    pub fn matches(&self, ts: i64) -> bool {
        let filter = self.locked_filter.unwrap_or(TimeFilter::All);
        let (y, m, d) = ts_to_ymd(ts);
        match filter {
            TimeFilter::All => true,
            TimeFilter::Year(sy) => y == sy,
            TimeFilter::Month(sy, sm) => y == sy && m == sm,
            TimeFilter::Day(sy, sm, sd) => y == sy && m == sm && d == sd,
        }
    }

    pub fn step_selection(&mut self, delta: isize) -> bool {
        if self.visible_filters.is_empty() {
            return false;
        }
        let cur = self
            .visible_filters
            .iter()
            .position(|f| *f == self.selected)
            .unwrap_or(0) as isize;
        let max_idx = self.visible_filters.len() as isize - 1;
        let next = (cur + delta).clamp(0, max_idx) as usize;
        if self.visible_filters[next] != self.selected {
            self.selected = self.visible_filters[next];
            self.scroll_to_target = Some(self.selected);
            return true;
        }
        false
    }
}

pub struct TimelineAction {
    pub open_path: Option<PathBuf>,
    pub select_path: Option<PathBuf>,
    pub select_click: Option<(PathBuf, bool, bool)>,
    pub open_new_window: Option<PathBuf>,
    pub copy_image: Option<PathBuf>,
    pub set_wallpaper: Option<PathBuf>,
    pub reveal_in_explorer: Option<PathBuf>,
    pub download_cloud: Option<PathBuf>,
    pub ai_vision_single: Option<(PathBuf, usize)>,
    pub ai_vision_batch: Option<(Vec<PathBuf>, usize)>,
    pub show_properties: Option<PathBuf>,
    pub toggle_favorite: Option<PathBuf>,
    pub delete_path: Option<PathBuf>,
    pub delete_selected: bool,
    pub move_path: Option<PathBuf>,
    pub move_selected: bool,
    pub drag_out_paths: Option<Vec<PathBuf>>,
    pub start_scan: bool,
    pub toggle_pause: bool,
    pub refresh_db: bool,
    pub switch_to_folders: bool,
    pub exit_embedded: bool,
    pub toggle_info: bool,
    pub toggle_edit: bool,
    pub config_changed: bool,
}

fn ts_to_ymd(ts: i64) -> (i32, u32, u32) {
    let local = ts.saturating_add(8 * 3600).max(0) as u64;
    let days = (local / 86_400) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year as i32, m as u32, d as u32)
}

fn draw_lock_icon(painter: &egui::Painter, center: Pos2, color: Color32, hole_color: Color32) {
    let body = Rect::from_center_size(Pos2::new(center.x, center.y + 1.4), Vec2::new(8.4, 6.0));
    let stroke = Stroke::new(1.25_f32, color);
    // 锁梁 U 形圆弧
    let arc_center = Pos2::new(center.x, body.top() - 0.8);
    let r = 2.6_f32;
    let pts: Vec<Pos2> = (0..=8)
        .map(|i| {
            let a = std::f32::consts::PI * (i as f32 / 8.0);
            Pos2::new(arc_center.x - r * a.cos(), arc_center.y - r * a.sin())
        })
        .collect();
    painter.add(egui::Shape::line(pts, stroke));
    painter.line_segment(
        [Pos2::new(arc_center.x - r, arc_center.y), Pos2::new(arc_center.x - r, body.top() + 0.5)],
        stroke,
    );
    painter.line_segment(
        [Pos2::new(arc_center.x + r, arc_center.y), Pos2::new(arc_center.x + r, body.top() + 0.5)],
        stroke,
    );
    // 锁体
    painter.rect_filled(body, CornerRadius::same(2), color);
    // 锁孔
    painter.circle_filled(body.center(), 1.1, hole_color);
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

fn draw_tree_connector(
    p: &egui::Painter,
    row_rect: Rect,
    base_x: f32,
    indent_step: f32,
    depth: usize,
    ancestors_continue: &[bool],
    is_last: bool,
    stroke: Stroke,
) {
    let cy = row_rect.center().y;
    for (lvl, &cont) in ancestors_continue.iter().enumerate() {
        if cont {
            let x = base_x + lvl as f32 * indent_step + 4.0;
            p.line_segment(
                [
                    Pos2::new(x, row_rect.top() - 2.0),
                    Pos2::new(x, row_rect.bottom() + 2.0),
                ],
                stroke,
            );
        }
    }
    if depth > 0 {
        let vx = base_x + (depth - 1) as f32 * indent_step + 4.0;
        let hx_end = vx + 10.0;
        let curve_r = 5.0_f32;
        p.line_segment(
            [Pos2::new(vx, row_rect.top() - 2.0), Pos2::new(vx, cy - curve_r)],
            stroke,
        );
        if !is_last {
            p.line_segment(
                [
                    Pos2::new(vx, cy - curve_r),
                    Pos2::new(vx, row_rect.bottom() + 2.0),
                ],
                stroke,
            );
        }
        let bezier = egui::epaint::QuadraticBezierShape::from_points_stroke(
            [
                Pos2::new(vx, cy - curve_r),
                Pos2::new(vx, cy),
                Pos2::new(vx + curve_r, cy),
            ],
            false,
            Color32::TRANSPARENT,
            stroke,
        );
        p.add(bezier);
        p.line_segment([Pos2::new(vx + curve_r, cy), Pos2::new(hx_end, cy)], stroke);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show_timeline(
    parent_ui: &mut egui::Ui,
    ctx: &egui::Context,
    records: &[PhotoRecord],
    selected_paths: &HashSet<PathBuf>,
    favorites: &HashSet<PathBuf>,
    favorites_only: &mut bool,
    downloading_files: &HashMap<PathBuf, f32>,
    search_query: &mut String,
    search_scope: &mut SearchScope,
    focus_search: &mut bool,
    search_reasons: &HashMap<PathBuf, String>,
    ai_providers: &[(usize, String)],
    time_tree: &mut TimeTreeState,
    scanner: &DeviceScanner,
    has_scanned_once: bool,
    layout: &mut GalleryLayout,
    thumb_size: &mut f32,
    show_sidebar: &mut bool,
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
) -> TimelineAction {
    let mut action = TimelineAction {
        open_path: None,
        select_path: None,
        select_click: None,
        open_new_window: None,
        copy_image: None,
        set_wallpaper: None,
        reveal_in_explorer: None,
        download_cloud: None,
        ai_vision_single: None,
        ai_vision_batch: None,
        show_properties: None,
        toggle_favorite: None,
        delete_path: None,
        delete_selected: false,
        move_path: None,
        move_selected: false,
        drag_out_paths: None,
        start_scan: false,
        toggle_pause: false,
        refresh_db: false,
        switch_to_folders: false,
        exit_embedded: false,
        toggle_info: false,
        toggle_edit: false,
        config_changed: false,
    };

    let running = scanner.is_running.load(Ordering::Relaxed);
    let paused = scanner.is_paused.load(Ordering::Relaxed);
    let found = scanner.found_images.load(Ordering::Relaxed);

    // 统计可见的时间树条目，支持收起侧栏时仍可用 ↑/↓ 切换
    let mut flat_filters: Vec<TimeFilter> = Vec::new();
    {
        let mut ym_tree: BTreeMap<i32, BTreeMap<u32, Vec<u32>>> = BTreeMap::new();
        for rec in records {
            let (y, m, d) = ts_to_ymd(rec.taken_ts);
            let days = ym_tree.entry(y).or_default().entry(m).or_default();
            if !days.contains(&d) {
                days.push(d);
            }
        }
        flat_filters.push(TimeFilter::All);
        for (year, months_map) in ym_tree.into_iter().rev() {
            flat_filters.push(TimeFilter::Year(year));
            if time_tree.expanded_years.contains(&year) {
                for (month, mut days) in months_map.into_iter().rev() {
                    flat_filters.push(TimeFilter::Month(year, month));
                    if time_tree.expanded_months.contains(&(year, month)) {
                        days.sort_unstable();
                        days.reverse();
                        for day in days {
                            flat_filters.push(TimeFilter::Day(year, month, day));
                        }
                    }
                }
            }
        }
    }
    time_tree.visible_filters = flat_filters;

    // 左侧时间层级树（带展开/收起丝滑动画）
    let sidebar_anim = ctx.animate_value_with_time(
        egui::Id::new("rupic_timeline_sidebar_anim"),
        if *show_sidebar { 1.0_f32 } else { 0.0_f32 },
        0.20,
    );
    if sidebar_anim > 0.02 {
        // 统计 年 -> 月 -> 日 数量
        let mut tree: BTreeMap<i32, BTreeMap<u32, BTreeMap<u32, usize>>> = BTreeMap::new();
        for rec in records {
            let (y, m, d) = ts_to_ymd(rec.taken_ts);
            *tree
                .entry(y)
                .or_default()
                .entry(m)
                .or_default()
                .entry(d)
                .or_insert(0) += 1;
        }

        let eased = 1.0 - (1.0 - sidebar_anim).powi(3);
        let mut panel = egui::SidePanel::left("rupic_time_tree").frame(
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
                    let view_resp = icons::view_mode_selector_button(ui, true)
                        .on_hover_tip(crate::i18n::t("切换视图", "Switch View"));
                    let view_popup = ui.make_persistent_id("rupic_tl_side_view_popup");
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
                            let _ = ui.selectable_label(true, crate::i18n::tr(crate::i18n::Tr::Timeline));
                            if ui.selectable_label(false, crate::i18n::tr(crate::i18n::Tr::Folders)).clicked() {
                                action.switch_to_folders = true;
                            }
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icons::sidebar_toggle_button(ui, false)
                            .on_hover_tip(crate::i18n::t("收起时间树", "Collapse Timeline"))
                            .clicked()
                        {
                            *show_sidebar = false;
                            action.config_changed = true;
                        }
                    });
                });
                ui.add_space(4.0);

                let r = ui.max_rect();
                ui.painter().line_segment(
                    [
                        Pos2::new(r.right() + 8.0, r.top() - 8.0),
                        Pos2::new(r.right() + 8.0, r.bottom() + 8.0),
                    ],
                    Stroke::new(1.0_f32, theme::border_subtle()),
                );

                let line_stroke = Stroke::new(1.1_f32, theme::tree_line_color());
                let indent_step = 16.0_f32;
                let row_h = 26.0_f32;

                egui::ScrollArea::vertical()
                    .id_salt("time_tree_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);

                        let draw_row = |ui: &mut egui::Ui,
                                        label: String,
                                        count: usize,
                                        depth: usize,
                                        ancestors: &[bool],
                                        is_last: bool,
                                        selected: bool,
                                        locked: bool|
                         -> egui::Response {
                            let (rect, resp) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), row_h),
                                Sense::click(),
                            );
                            if selected {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(6),
                                    theme::accent_bg(),
                                );
                                ui.painter().rect_filled(
                                    Rect::from_min_size(
                                        Pos2::new(rect.left() + 1.0, rect.top() + 5.0),
                                        Vec2::new(2.5, row_h - 10.0),
                                    ),
                                    CornerRadius::same(2),
                                    theme::accent(),
                                );
                            } else if resp.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(6),
                                    theme::bg_pill_hover(),
                                );
                            }
                            let p = ui.painter();
                            let base_x = rect.left() + 8.0;
                            draw_tree_connector(
                                p,
                                rect,
                                base_x,
                                indent_step,
                                depth,
                                ancestors,
                                is_last,
                                line_stroke,
                            );
                            let text_x = base_x + depth as f32 * indent_step + 14.0;
                            let text_rect = p.text(
                                Pos2::new(text_x, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                label,
                                egui::FontId::proportional(12.0),
                                if selected {
                                    Color32::WHITE
                                } else {
                                    theme::text_primary()
                                },
                            );
                            if locked {
                                let icon_color = if selected {
                                    Color32::WHITE
                                } else {
                                    theme::accent()
                                };
                                draw_lock_icon(
                                    p,
                                    Pos2::new(text_rect.right() + 9.0, rect.center().y),
                                    icon_color,
                                    if selected { theme::accent_bg() } else { theme::bg_surface() },
                                );
                            }
                            p.text(
                                Pos2::new(rect.right() - 6.0, rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                format!("{count}"),
                                egui::FontId::proportional(10.5),
                                theme::text_muted(),
                            );
                            resp
                        };

                        let all_resp = draw_row(
                            ui,
                            crate::i18n::t("全部时间", "All Time").to_owned(),
                            records.len(),
                            0,
                            &[],
                            false,
                            time_tree.selected == TimeFilter::All,
                            false,
                        );
                        if all_resp.clicked() {
                            time_tree.selected = TimeFilter::All;
                            time_tree.locked_filter = None;
                            time_tree.scroll_to_target = Some(TimeFilter::All);
                            action.exit_embedded = true;
                        }
                        if time_tree.locked_filter.is_some() {
                            all_resp.context_menu(|ui| {
                                if ui
                                    .button(crate::i18n::t("解锁范围", "Unlock Scope"))
                                    .clicked()
                                {
                                    time_tree.locked_filter = None;
                                    ui.close_menu();
                                }
                            });
                        }

                        let years: Vec<(i32, BTreeMap<u32, BTreeMap<u32, usize>>)> =
                            tree.into_iter().rev().collect();
                        let y_len = years.len();
                        for (yi, (year, months_map)) in years.into_iter().enumerate() {
                            let y_last = yi + 1 == y_len;
                            let y_count: usize = months_map
                                .values()
                                .flat_map(|dm| dm.values())
                                .sum();
                            let y_filter = TimeFilter::Year(year);
                            let y_sel = time_tree.selected == y_filter;
                            let y_locked = time_tree.locked_filter == Some(y_filter);
                            let y_label = if crate::i18n::is_english() {
                                format!("{year}")
                            } else {
                                format!("{year} 年")
                            };
                            let y_resp = draw_row(
                                ui,
                                y_label,
                                y_count,
                                1,
                                &[],
                                y_last,
                                y_sel,
                                y_locked,
                            );
                            if y_resp.clicked() {
                                if y_sel {
                                    if time_tree.expanded_years.contains(&year) {
                                        time_tree.expanded_years.remove(&year);
                                    } else {
                                        time_tree.expanded_years.insert(year);
                                    }
                                } else {
                                    time_tree.selected = y_filter;
                                    time_tree.expanded_years.insert(year);
                                    time_tree.scroll_to_target = Some(y_filter);
                                }
                            }
                            y_resp.context_menu(|ui| {
                                if y_locked {
                                    if ui
                                        .button(crate::i18n::t("解锁范围", "Unlock Scope"))
                                        .clicked()
                                    {
                                        time_tree.locked_filter = None;
                                        ui.close_menu();
                                    }
                                } else {
                                    if ui
                                        .button(crate::i18n::t(
                                            "锁定在当前范围",
                                            "Lock to This Scope",
                                        ))
                                        .clicked()
                                    {
                                        time_tree.locked_filter = Some(y_filter);
                                        time_tree.selected = y_filter;
                                        time_tree.expanded_years.insert(year);
                                        ui.close_menu();
                                    }
                                    if time_tree.locked_filter.is_some()
                                        && ui
                                            .button(crate::i18n::t("解锁范围", "Unlock Scope"))
                                            .clicked()
                                    {
                                        time_tree.locked_filter = None;
                                        ui.close_menu();
                                    }
                                }
                            });

                            if !time_tree.expanded_years.contains(&year) {
                                continue;
                            }
                            let months: Vec<(u32, BTreeMap<u32, usize>)> =
                                months_map.into_iter().rev().collect();
                            let m_len = months.len();
                            for (mi, (month, days_map)) in months.into_iter().enumerate() {
                                let m_last = mi + 1 == m_len;
                                let m_count: usize = days_map.values().sum();
                                let m_filter = TimeFilter::Month(year, month);
                                let m_sel = time_tree.selected == m_filter;
                                let m_locked = time_tree.locked_filter == Some(m_filter);
                                let m_label = if crate::i18n::is_english() {
                                    format!("{month:02}")
                                } else {
                                    format!("{month:02} 月")
                                };
                                let m_anc = [!y_last];
                                let m_resp = draw_row(
                                    ui,
                                    m_label,
                                    m_count,
                                    2,
                                    &m_anc,
                                    m_last,
                                    m_sel,
                                    m_locked,
                                );
                                if m_resp.clicked() {
                                    if m_sel {
                                        if time_tree.expanded_months.contains(&(year, month)) {
                                            time_tree.expanded_months.remove(&(year, month));
                                        } else {
                                            time_tree.expanded_months.insert((year, month));
                                        }
                                    } else {
                                        time_tree.selected = m_filter;
                                        time_tree.expanded_months.insert((year, month));
                                        time_tree.scroll_to_target = Some(m_filter);
                                    }
                                }
                                m_resp.context_menu(|ui| {
                                    if m_locked {
                                        if ui
                                            .button(crate::i18n::t("解锁范围", "Unlock Scope"))
                                            .clicked()
                                        {
                                            time_tree.locked_filter = None;
                                            ui.close_menu();
                                        }
                                    } else {
                                        if ui
                                            .button(crate::i18n::t(
                                                "锁定在当前范围",
                                                "Lock to This Scope",
                                            ))
                                            .clicked()
                                        {
                                            time_tree.locked_filter = Some(m_filter);
                                            time_tree.selected = m_filter;
                                            time_tree.expanded_years.insert(year);
                                            time_tree.expanded_months.insert((year, month));
                                            ui.close_menu();
                                        }
                                        if time_tree.locked_filter.is_some()
                                            && ui
                                                .button(crate::i18n::t("解锁范围", "Unlock Scope"))
                                                .clicked()
                                        {
                                            time_tree.locked_filter = None;
                                            ui.close_menu();
                                        }
                                    }
                                });

                                if !time_tree.expanded_months.contains(&(year, month)) {
                                    continue;
                                }
                                let days: Vec<(u32, usize)> = days_map.into_iter().rev().collect();
                                let d_len = days.len();
                                for (di, (day, d_count)) in days.into_iter().enumerate() {
                                    let d_last = di + 1 == d_len;
                                    let d_filter = TimeFilter::Day(year, month, day);
                                    let d_sel = time_tree.selected == d_filter;
                                    let d_locked = time_tree.locked_filter == Some(d_filter);
                                    let d_label = if crate::i18n::is_english() {
                                        format!("{day:02}")
                                    } else {
                                        format!("{day:02} 日")
                                    };
                                    let d_anc = [!y_last, !m_last];
                                    let d_resp = draw_row(
                                        ui,
                                        d_label,
                                        d_count,
                                        3,
                                        &d_anc,
                                        d_last,
                                        d_sel,
                                        d_locked,
                                    );
                                    if d_resp.clicked() {
                                        time_tree.selected = d_filter;
                                        time_tree.scroll_to_target = Some(d_filter);
                                    }
                                    d_resp.context_menu(|ui| {
                                        if d_locked {
                                            if ui
                                                .button(crate::i18n::t("解锁范围", "Unlock Scope"))
                                                .clicked()
                                            {
                                                time_tree.locked_filter = None;
                                                ui.close_menu();
                                            }
                                        } else {
                                            if ui
                                                .button(crate::i18n::t(
                                                    "锁定在当前范围",
                                                    "Lock to This Scope",
                                                ))
                                                .clicked()
                                            {
                                                time_tree.locked_filter = Some(d_filter);
                                                time_tree.selected = d_filter;
                                                ui.close_menu();
                                            }
                                            if time_tree.locked_filter.is_some()
                                                && ui
                                                    .button(crate::i18n::t(
                                                        "解锁范围",
                                                        "Unlock Scope",
                                                    ))
                                                    .clicked()
                                            {
                                                time_tree.locked_filter = None;
                                                ui.close_menu();
                                            }
                                        }
                                    });
                                }
                    }
                }
            });
    });
    }

    // 顶部细栏：左（侧栏开关 + 扫描），右（布局下拉 + 视图下拉 + 刷新图标）
    egui::TopBottomPanel::top("rupic_timeline_toolbar")
        .frame(
            egui::Frame::new()
                .fill(theme::bg_surface())
                .inner_margin(Margin::symmetric(12, 6)),
        )
        .show_inside(parent_ui, |ui| {
            ui.horizontal(|ui| {
                if !*show_sidebar {
                    if icons::sidebar_toggle_button(ui, false)
                        .on_hover_tip(crate::i18n::t("展开时间树", "Expand Timeline"))
                        .clicked()
                    {
                        *show_sidebar = true;
                        action.config_changed = true;
                    }
                    ui.add_space(6.0);
                }

                if embedded_viewer {
                    if theme::pill_button(ui, crate::i18n::tr(crate::i18n::Tr::BackToLibrary), false)
                        .on_hover_tip(crate::i18n::t("返回时间线图库 (Esc / Backspace)", "Back to timeline (Esc / Backspace)"))
                        .clicked()
                    {
                        action.exit_embedded = true;
                    }
                } else if running {
                    if theme::pill_button(
                        ui,
                        if paused {
                            crate::i18n::t("继续", "Resume")
                        } else {
                            crate::i18n::t("暂停", "Pause")
                        },
                        true,
                    )
                    .clicked()
                    {
                        action.toggle_pause = true;
                    }
                    ui.add(egui::Spinner::new().size(13.0));
                    ui.label(
                        egui::RichText::new(if crate::i18n::is_english() {
                            format!("Scanning... {found} found")
                        } else {
                            format!("扫描中... 已发现 {found} 张")
                        })
                            .size(11.5)
                            .color(theme::text_muted()),
                    );
                    ctx.request_repaint_after(std::time::Duration::from_millis(400));
                } else if !has_scanned_once {
                    if theme::pill_button(
                        ui,
                        crate::i18n::t("全设备扫描", "Scan Device"),
                        false,
                    )
                    .clicked()
                    {
                        action.start_scan = true;
                    }
                } else if let Some((y, m, d)) = time_tree.visible_ymd {
                    let y_lbl = format!("{y:04}");
                    let m_lbl = format!("{m:02}");
                    let d_lbl = format!("{d:02}");
                    let y_resp = ui.add(
                        egui::Label::new(
                            egui::RichText::new(&y_lbl)
                                .size(12.0)
                                .color(theme::text_muted()),
                        )
                        .selectable(false)
                        .sense(Sense::click()),
                    );
                    if y_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if y_resp.clicked() {
                        time_tree.selected = TimeFilter::Year(y);
                        time_tree.expanded_years.insert(y);
                        time_tree.scroll_to_target = Some(TimeFilter::Year(y));
                        if matches!(
                            time_tree.locked_filter,
                            Some(TimeFilter::Month(_, _)) | Some(TimeFilter::Day(_, _, _))
                        ) {
                            time_tree.locked_filter = Some(TimeFilter::Year(y));
                        }
                    }
                    ui.label(
                        egui::RichText::new("/")
                            .size(12.0)
                            .color(theme::text_muted()),
                    );
                    let m_resp = ui.add(
                        egui::Label::new(
                            egui::RichText::new(&m_lbl)
                                .size(12.0)
                                .color(theme::text_muted()),
                        )
                        .selectable(false)
                        .sense(Sense::click()),
                    );
                    if m_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if m_resp.clicked() {
                        time_tree.selected = TimeFilter::Month(y, m);
                        time_tree.expanded_years.insert(y);
                        time_tree.expanded_months.insert((y, m));
                        time_tree.scroll_to_target = Some(TimeFilter::Month(y, m));
                        if matches!(time_tree.locked_filter, Some(TimeFilter::Day(_, _, _))) {
                            time_tree.locked_filter = Some(TimeFilter::Month(y, m));
                        }
                    }
                    ui.label(
                        egui::RichText::new("/")
                            .size(12.0)
                            .color(theme::text_muted()),
                    );
                    let d_resp = ui.add(
                        egui::Label::new(
                            egui::RichText::new(&d_lbl)
                                .size(12.0)
                                .color(theme::text_muted()),
                        )
                        .selectable(false)
                        .sense(Sense::click()),
                    );
                    if d_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if d_resp.clicked() {
                        time_tree.selected = TimeFilter::Day(y, m, d);
                        time_tree.scroll_to_target = Some(TimeFilter::Day(y, m, d));
                    }
                    if time_tree.locked_filter.is_some() {
                        ui.add_space(6.0);
                        if theme::pill_button(
                            ui,
                            crate::i18n::t("解锁范围 ×", "Unlock ×"),
                            true,
                        )
                        .clicked()
                        {
                            time_tree.locked_filter = None;
                        }
                    }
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
                        let layout_resp =
                            icons::layout_selector_button(ui, *layout).on_hover_tip(crate::i18n::t("切换布局", "Switch Layout"));
                        let popup_id = ui.make_persistent_id("rupic_tl_layout_popup");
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
                        let scope_resp = icons::search_scope_button(ui).on_hover_tip(
                            if *search_scope == SearchScope::CurrentFolder {
                                crate::i18n::t("搜索范围：当前时间段", "Scope: Current range")
                            } else {
                                crate::i18n::t("搜索范围：整个图库", "Scope: Whole library")
                            },
                        );
                        let scope_popup = ui.make_persistent_id("rupic_tl_search_scope_popup");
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
                                        crate::i18n::t("当前范围", "Current Scope"),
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
                        if !search_query.is_empty()
                            && ui
                                .small_button("×")
                                .on_hover_tip(crate::i18n::t("清除搜索", "Clear"))
                                .clicked()
                        {
                            search_query.clear();
                        }
                        let hint = if *search_scope == SearchScope::CurrentFolder {
                            crate::i18n::t("搜当前范围", "Search scope")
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

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::bg_canvas())
                .inner_margin(if embedded_viewer {
                    Margin::ZERO
                } else {
                    Margin::symmetric(10, 10)
                }),
        )
        .show_inside(parent_ui, |ui| {
            if embedded_viewer {
                render_embedded(ui, cache, thumb_textures);
                return;
            }
            // 侧栏收起时，将呼吸短横条内嵌在看图栏左侧（无独立侧栏边框）
            if !*show_sidebar && !records.is_empty() {
                let full_rect = ui.available_rect_before_wrap();
                let strip_w = 24.0_f32;
                let strip_rect = Rect::from_min_max(
                    full_rect.min,
                    Pos2::new(full_rect.left() + strip_w, full_rect.bottom()),
                );
                let gallery_rect = Rect::from_min_max(
                    Pos2::new(full_rect.left() + strip_w + 4.0, full_rect.top()),
                    full_rect.max,
                );

                let time = ctx.input(|i| i.time);
                let pulse = ((time * 4.5).sin() * 0.5 + 0.5) as f32;

                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(strip_rect), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("time_minibar_inline_scroll")
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                        )
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add_space(28.0);
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                            match time_tree.locked_filter {
                                Some(TimeFilter::Month(sy, sm)) => {
                                    // 仅在锁定到某月时：粗条为月，细条为日
                                    let mut days_map: BTreeMap<u32, usize> = BTreeMap::new();
                                    let mut m_total = 0usize;
                                    for rec in records {
                                        let (y, m, d) = ts_to_ymd(rec.taken_ts);
                                        if y == sy && m == sm {
                                            m_total += 1;
                                            *days_map.entry(d).or_insert(0) += 1;
                                        }
                                    }
                                    let m_active = matches!(time_tree.selected, TimeFilter::Month(y, m) if y == sy && m == sm);
                                    let (m_rect, m_resp) =
                                        ui.allocate_exact_size(Vec2::new(22.0, 12.0), Sense::click());
                                    let m_hov = m_resp.hovered();
                                    if m_hov {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                        ctx.request_repaint();
                                    }
                                    let bw = if m_hov { 14.0 + pulse * 5.0 } else if m_active { 16.0 } else { 14.0 };
                                    let bh = if m_hov { 4.2 + pulse * 0.8 } else { 3.5 };
                                    let bc = if m_active || m_hov { theme::accent() } else { Color32::from_rgb(138, 144, 158) };
                                    ui.painter().rect_filled(
                                        Rect::from_min_size(Pos2::new(m_rect.left() + 2.0, m_rect.center().y - bh * 0.5), Vec2::new(bw, bh)),
                                        CornerRadius::same(2),
                                        bc,
                                    );
                                    if m_resp.on_hover_tip(format!("{sy:04}/{sm:02} · {m_total}")).clicked() {
                                        let target = if m_active { TimeFilter::All } else { TimeFilter::Month(sy, sm) };
                                        time_tree.selected = target;
                                        time_tree.scroll_to_target = Some(target);
                                        if m_active {
                                            time_tree.locked_filter = None;
                                        }
                                    }
                                    for (day, d_count) in days_map.into_iter().rev() {
                                        let d_active = matches!(time_tree.selected, TimeFilter::Day(y, m, sd) if y == sy && m == sm && sd == day);
                                        let (d_rect, d_resp) =
                                            ui.allocate_exact_size(Vec2::new(22.0, 9.0), Sense::click());
                                        let d_hov = d_resp.hovered();
                                        if d_hov {
                                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                            ctx.request_repaint();
                                        }
                                        let dw = if d_hov { 9.0 + pulse * 4.5 } else if d_active { 11.0 } else { 9.0 };
                                        let dh = if d_hov { 2.8 + pulse * 0.6 } else { 2.2 };
                                        let dc = if d_active || d_hov { theme::accent() } else { Color32::from_rgb(78, 82, 92) };
                                        ui.painter().rect_filled(
                                            Rect::from_min_size(Pos2::new(d_rect.left() + 2.0, d_rect.center().y - dh * 0.5), Vec2::new(dw, dh)),
                                            CornerRadius::same(2),
                                            dc,
                                        );
                                        if d_resp.on_hover_tip(format!("{sm:02}/{day:02} · {d_count}")).clicked() {
                                            let target = if d_active { TimeFilter::Month(sy, sm) } else { TimeFilter::Day(sy, sm, day) };
                                            time_tree.selected = target;
                                            time_tree.scroll_to_target = Some(target);
                                        }
                                    }
                                }
                                _ => {
                                    // 默认始终展示全部年份与月份：粗条为年，细条为月
                                    let mut ym_tree: BTreeMap<i32, BTreeMap<u32, usize>> = BTreeMap::new();
                                    for rec in records {
                                        let (y, m, _) = ts_to_ymd(rec.taken_ts);
                                        *ym_tree.entry(y).or_default().entry(m).or_insert(0) += 1;
                                    }
                                    let active_ym = match time_tree.selected {
                                        TimeFilter::Year(y) => Some((y, None)),
                                        TimeFilter::Month(y, m) | TimeFilter::Day(y, m, _) => Some((y, Some(m))),
                                        TimeFilter::All => time_tree.visible_ymd.map(|(y, m, _)| (y, Some(m))),
                                    };
                                    for (year, months_map) in ym_tree.into_iter().rev() {
                                        let y_count: usize = months_map.values().sum();
                                        let y_active = matches!(active_ym, Some((ay, _)) if ay == year);
                                        let (y_rect, y_resp) =
                                            ui.allocate_exact_size(Vec2::new(22.0, 12.0), Sense::click());
                                        let y_hov = y_resp.hovered();
                                        if y_hov {
                                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                            ctx.request_repaint();
                                        }
                                        let bw = if y_hov { 14.0 + pulse * 5.0 } else if y_active { 16.0 } else { 14.0 };
                                        let bh = if y_hov { 4.2 + pulse * 0.8 } else { 3.5 };
                                        let bc = if y_active || y_hov { theme::accent() } else { Color32::from_rgb(138, 144, 158) };
                                        ui.painter().rect_filled(
                                            Rect::from_min_size(Pos2::new(y_rect.left() + 2.0, y_rect.center().y - bh * 0.5), Vec2::new(bw, bh)),
                                            CornerRadius::same(2),
                                            bc,
                                        );
                                        if y_resp.on_hover_tip(format!("{year} · {y_count}")).clicked() {
                                            let target = TimeFilter::Year(year);
                                            time_tree.selected = target;
                                            time_tree.scroll_to_target = Some(target);
                                            if time_tree.locked_filter.is_some()
                                                && !matches!(time_tree.locked_filter, Some(TimeFilter::Year(ly)) if ly == year)
                                            {
                                                time_tree.locked_filter = None;
                                            }
                                        }
                                        for (month, m_count) in months_map.into_iter().rev() {
                                            let m_active = matches!(active_ym, Some((ay, Some(am))) if ay == year && am == month);
                                            let (m_rect, m_resp) =
                                                ui.allocate_exact_size(Vec2::new(22.0, 9.0), Sense::click());
                                            let m_hov = m_resp.hovered();
                                            if m_hov {
                                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                                ctx.request_repaint();
                                            }
                                            let mw = if m_hov { 9.0 + pulse * 4.5 } else if m_active { 11.0 } else { 9.0 };
                                            let mh = if m_hov { 2.8 + pulse * 0.6 } else { 2.2 };
                                            let mc = if m_active || m_hov { theme::accent() } else { Color32::from_rgb(78, 82, 92) };
                                            ui.painter().rect_filled(
                                                Rect::from_min_size(Pos2::new(m_rect.left() + 2.0, m_rect.center().y - mh * 0.5), Vec2::new(mw, mh)),
                                                CornerRadius::same(2),
                                                mc,
                                            );
                                            if m_resp.on_hover_tip(format!("{year}/{month:02} · {m_count}")).clicked() {
                                                let target = TimeFilter::Month(year, month);
                                                time_tree.selected = target;
                                                time_tree.scroll_to_target = Some(target);
                                                if time_tree.locked_filter.is_some()
                                                    && !matches!(time_tree.locked_filter, Some(TimeFilter::Month(ly, lm)) if ly == year && lm == month)
                                                {
                                                    time_tree.locked_filter = None;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        });
                });

                // 后续图库在右侧剩余区域内渲染
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(gallery_rect), |ui| {
                    render_timeline_gallery(ui, ctx, records, selected_paths, favorites, downloading_files, search_reasons, ai_providers, time_tree, layout, thumb_size, running, cache, thumb_textures, &mut action);
                });
                return;
            }

            render_timeline_gallery(ui, ctx, records, selected_paths, favorites, downloading_files, search_reasons, ai_providers, time_tree, layout, thumb_size, running, cache, thumb_textures, &mut action);
        });

    action
}

#[allow(clippy::too_many_arguments)]
fn render_timeline_gallery(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    records: &[PhotoRecord],
    selected_paths: &HashSet<PathBuf>,
    favorites: &HashSet<PathBuf>,
    downloading_files: &HashMap<PathBuf, f32>,
    search_reasons: &HashMap<PathBuf, String>,
    ai_providers: &[(usize, String)],
    time_tree: &mut TimeTreeState,
    layout: &mut GalleryLayout,
    thumb_size: &mut f32,
    running: bool,
    cache: &mut ImageCache,
    thumb_textures: &mut HashMap<PathBuf, egui::TextureHandle>,
    action: &mut TimelineAction,
) {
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

            let filtered: Vec<&PhotoRecord> = records
                .iter()
                .filter(|r| time_tree.matches(r.taken_ts))
                .collect();

            if filtered.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.36);
                    ui.label(
                        egui::RichText::new(if records.is_empty() {
                            crate::i18n::t("时间线图库为空，点击下方按钮扫描设备建立图片库", "Library is empty. Click below to scan your device.")
                        } else {
                            crate::i18n::t("该时间段内没有图片", "No images in this period")
                        })
                        .size(13.5)
                        .color(theme::text_muted()),
                    );
                    if records.is_empty() && !running {
                        ui.add_space(12.0);
                        if theme::pill_button(ui, crate::i18n::t("  全设备扫描  ", "  Scan Device  "), true).clicked() {
                            action.start_scan = true;
                        }
                    }
                });
                return;
            }

            let mut groups: Vec<((i32, u32, u32), String, Vec<&PhotoRecord>)> = Vec::new();
            for rec in filtered {
                let (y, m, d) = ts_to_ymd(rec.taken_ts);
                let day = format!("{y:04} / {m:02} / {d:02}");
                if let Some(last) = groups.last_mut() {
                    if last.0 == (y, m, d) {
                        last.2.push(rec);
                        continue;
                    }
                }
                groups.push(((y, m, d), day, vec![rec]));
            }

            let spacing = 8.0_f32;
            let avail_w = ui.available_width().max(120.0);
            let cols = ((avail_w + spacing) / (*thumb_size + spacing))
                .floor()
                .max(1.0) as usize;
            let card_w = (avail_w - spacing * (cols as f32 - 1.0)) / cols as f32;

            let mut uploaded = 0usize;
            let mut pending = false;

            time_tree.visible_day_label.clear();
            time_tree.visible_ymd = None;
            egui::ScrollArea::vertical()
                .id_salt("rupic_timeline_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (gi, (ymd, day_label, items)) in groups.into_iter().enumerate() {
                        if gi > 0 {
                            ui.add_space(22.0);
                        } else {
                            ui.add_space(6.0);
                        }
                        let hdr_resp = ui.label(
                            egui::RichText::new(format!("{day_label}  ({})", items.len()))
                                .size(13.0)
                                .strong()
                                .color(theme::text_primary()),
                        );
                        if let Some(target) = time_tree.scroll_to_target {
                            let matched = match target {
                                TimeFilter::All => gi == 0,
                                TimeFilter::Year(sy) => ymd.0 == sy,
                                TimeFilter::Month(sy, sm) => ymd.0 == sy && ymd.1 == sm,
                                TimeFilter::Day(sy, sm, sd) => {
                                    ymd.0 == sy && ymd.1 == sm && ymd.2 == sd
                                }
                            };
                            if matched {
                                hdr_resp.scroll_to_me(Some(egui::Align::TOP));
                                time_tree.scroll_to_target = None;
                            }
                        }
                        ui.add_space(10.0);

                        let (group_h, rel_rects) = match *layout {
                            GalleryLayout::Grid => {
                                let card_h = card_w * 0.72;
                                let rows = items.len().div_ceil(cols);
                                let h =
                                    rows as f32 * card_h + rows.saturating_sub(1) as f32 * spacing;
                                let mut rs = Vec::with_capacity(items.len());
                                for idx in 0..items.len() {
                                    let r = idx / cols;
                                    let c = idx % cols;
                                    rs.push((
                                        c as f32 * (card_w + spacing),
                                        r as f32 * (card_h + spacing),
                                        card_h,
                                    ));
                                }
                                (h, rs)
                            }
                            GalleryLayout::Masonry => {
                                let mut col_h = vec![0.0_f32; cols];
                                let mut rs = Vec::with_capacity(items.len());
                                for rec in &items {
                                    let (ci, &cy) = col_h
                                        .iter()
                                        .enumerate()
                                        .min_by(|a, b| {
                                            a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal)
                                        })
                                        .unwrap();
                                    let aspect = if rec.width > 0 && rec.height > 0 {
                                        (rec.height as f32 / rec.width as f32).clamp(0.45, 2.2)
                                    } else {
                                        0.75
                                    };
                                    let ch = (card_w * aspect).round();
                                    rs.push((ci as f32 * (card_w + spacing), cy, ch));
                                    col_h[ci] = cy + ch + spacing;
                                }
                                let h = col_h.into_iter().fold(0.0_f32, f32::max).max(1.0);
                                (h, rs)
                            }
                        };

                        let (grect, _) =
                            ui.allocate_exact_size(Vec2::new(avail_w, group_h), Sense::hover());
                        let clip = ui.clip_rect();
                        if time_tree.visible_day_label.is_empty()
                            && grect.bottom() > clip.top() + 8.0
                        {
                            time_tree.visible_day_label = day_label.clone();
                            time_tree.visible_ymd = Some(ymd);
                        }
                        if grect.bottom() < clip.top() - 80.0
                            || grect.top() > clip.bottom() + 80.0
                        {
                            continue;
                        }

                        for (rec, (x, y, ch)) in items.iter().zip(rel_rects.into_iter()) {
                            let rect =
                                Rect::from_min_size(grect.min + Vec2::new(x, y), Vec2::new(card_w, ch));
                            if rect.bottom() < clip.top() - 40.0
                                || rect.top() > clip.bottom() + 40.0
                            {
                                continue;
                            }

                            let resp = ui.interact(
                                rect,
                                egui::Id::new(("tl_card", &rec.path)),
                                Sense::click(),
                            );
                            cache.request_thumb(&rec.path);
                            if !thumb_textures.contains_key(&rec.path) {
                                if let Some((w, h, rgba)) = cache.get_thumb(&rec.path) {
                                    if uploaded < 8 {
                                        let ci = egui::ColorImage::from_rgba_unmultiplied(
                                            [*w as usize, *h as usize],
                                            rgba,
                                        );
                                        let tex = ctx.load_texture(
                                            format!("thumb:{}", rec.path.display()),
                                            ci,
                                            egui::TextureOptions::LINEAR,
                                        );
                                        thumb_textures.insert(rec.path.clone(), tex);
                                        uploaded += 1;
                                    } else {
                                        pending = true;
                                    }
                                }
                            }

                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(7),
                                theme::card_placeholder(),
                            );
                            if let Some(tex) = thumb_textures.get(&rec.path) {
                                let uv = match *layout {
                                    GalleryLayout::Grid => cover_uv(tex.size_vec2(), rect.size()),
                                    GalleryLayout::Masonry => Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                };
                                egui::Image::from_texture(tex)
                                    .uv(uv)
                                    .corner_radius(CornerRadius::same(7))
                                    .paint_at(ui, rect);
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
                                        sw: 7,
                                        se: 7,
                                    },
                                    Color32::from_rgba_unmultiplied(12, 12, 16, 195),
                                );
                                let name = rec
                                    .path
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
                                ui.painter().rect_stroke(
                                    rect,
                                    CornerRadius::same(7),
                                    Stroke::new(
                                        1.5_f32,
                                        Color32::from_rgba_unmultiplied(255, 255, 255, 90),
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            if selected_paths.contains(&rec.path) {
                                ui.painter().rect_stroke(
                                    rect,
                                    CornerRadius::same(7),
                                    Stroke::new(2.0_f32, theme::accent()),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            let is_cloud = crate::win_shell::is_cloud_placeholder(&rec.path);
                            if is_cloud {
                                icons::paint_cloud_badge(
                                    ui.painter(),
                                    Pos2::new(rect.right(), rect.top()),
                                );
                            }
                            if favorites.contains(&rec.path) {
                                icons::paint_star_badge(ui.painter(), rect.left_top());
                            }
                            if let Some(&prog) = downloading_files.get(&rec.path) {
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
                            let resp = if let Some(reason) = search_reasons.get(&rec.path) {
                                resp.on_hover_tip(reason.as_str())
                            } else {
                                resp
                            };
                            if resp.double_clicked() {
                                action.open_path = Some(rec.path.clone());
                            } else if resp.clicked() {
                                let (ctrl, shift) = ctx.input(|i| (i.modifiers.ctrl, i.modifiers.shift));
                                action.select_path = Some(rec.path.clone());
                                action.select_click = Some((rec.path.clone(), ctrl, shift));
                            }
                            let is_multi = selected_paths.len() > 1 && selected_paths.contains(&rec.path);
                            resp.context_menu(|ui| {
                                ui.set_min_width(160.0);
                                if is_multi {
                                    if ui.button(format!("{} ({})", crate::i18n::tr(crate::i18n::Tr::CopyImagePath), selected_paths.len())).clicked() {
                                        let joined = records
                                            .iter()
                                            .filter(|r| selected_paths.contains(&r.path))
                                            .map(|r| r.path.to_string_lossy().into_owned())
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
                                            let batch: Vec<PathBuf> = records
                                                .iter()
                                                .filter(|r| selected_paths.contains(&r.path))
                                                .map(|r| r.path.clone())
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
                                                        let batch: Vec<PathBuf> = records
                                                            .iter()
                                                            .filter(|r| {
                                                                selected_paths.contains(&r.path)
                                                            })
                                                            .map(|r| r.path.clone())
                                                            .collect();
                                                        action.ai_vision_batch =
                                                            Some((batch, *idx));
                                                        ui.close_menu();
                                                    }
                                                }
                                            },
                                        );
                                    }
                                    ui.separator();
                                }
                                if ui.button(crate::i18n::tr(crate::i18n::Tr::OpenNewWindow)).clicked() {
                                    action.open_new_window = Some(rec.path.clone());
                                    ui.close_menu();
                                }
                                if ui.button(crate::i18n::tr(crate::i18n::Tr::CopyImage)).clicked() {
                                    action.copy_image = Some(rec.path.clone());
                                    ui.close_menu();
                                }
                                if ui.button(crate::i18n::tr(crate::i18n::Tr::CopyImagePath)).clicked() {
                                    ctx.copy_text(rec.path.to_string_lossy().into_owned());
                                    ui.close_menu();
                                }
                                if ui.button(crate::i18n::tr(crate::i18n::Tr::RevealInExplorer)).clicked() {
                                    action.reveal_in_explorer = Some(rec.path.clone());
                                    ui.close_menu();
                                }
                                if is_cloud && ui.button(crate::i18n::tr(crate::i18n::Tr::DownloadCloud)).clicked() {
                                    action.download_cloud = Some(rec.path.clone());
                                    ui.close_menu();
                                }
                                if ui.button(crate::i18n::tr(crate::i18n::Tr::SetWallpaper)).clicked() {
                                    action.set_wallpaper = Some(rec.path.clone());
                                    ui.close_menu();
                                }
                                let is_fav = favorites.contains(&rec.path);
                                let fav_label = if is_fav {
                                    crate::i18n::t("取消收藏", "Remove from Favorites")
                                } else {
                                    crate::i18n::t("加入收藏", "Add to Favorites")
                                };
                                if ui.button(fav_label).clicked() {
                                    action.toggle_favorite = Some(rec.path.clone());
                                    ui.close_menu();
                                }
                                if ai_providers.len() == 1 {
                                    let (idx, ref name) = ai_providers[0];
                                    if ui.button(format!("{}: {name}", crate::i18n::tr(crate::i18n::Tr::CallAiModel))).clicked() {
                                        action.ai_vision_single = Some((rec.path.clone(), idx));
                                        ui.close_menu();
                                    }
                                } else if ai_providers.len() > 1 {
                                    ui.menu_button(crate::i18n::tr(crate::i18n::Tr::CallAiModel), |ui| {
                                        for (idx, name) in ai_providers {
                                            if ui.button(name).clicked() {
                                                action.ai_vision_single =
                                                    Some((rec.path.clone(), *idx));
                                                ui.close_menu();
                                            }
                                        }
                                    });
                                }
                                if ui.button(crate::i18n::tr(crate::i18n::Tr::Properties)).clicked() {
                                    action.show_properties = Some(rec.path.clone());
                                    ui.close_menu();
                                }
                                if selected_paths.contains(&rec.path) && selected_paths.len() > 1 {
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
                                    action.move_path = Some(rec.path.clone());
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui.button(crate::i18n::tr(crate::i18n::Tr::DeleteToRecycle)).clicked() {
                                    action.delete_path = Some(rec.path.clone());
                                    ui.close_menu();
                                }
                            });
                        }
                    }
                });

            if pending {
                ctx.request_repaint();
            }
}
