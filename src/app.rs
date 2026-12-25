use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, Key, Margin, ResizeDirection, Sense, Stroke, Vec2,
};

use crate::ai_vision::{AiProfileConfig, AiVisionManager};
use crate::cache::{ImageCache, ImageKey};
use crate::cli::LaunchMode;
use crate::config::{AppConfig, GalleryLayout, LastView, SearchScope, SortBy, StartupScreen, ThemeMode};
use crate::device_scanner::{self, DeviceScanner};
use crate::fonts;
use crate::library_db::{LibraryDb, PhotoRecord};
use crate::scanner;
use crate::ui::ai_window;
use crate::ui::browser;
use crate::ui::dedup_window;
use crate::ui::editor;
use crate::ui::filmstrip::{self, DockSide};
use crate::ui::icons;
use crate::ui::info_panel;
use crate::ui::settings_panel;
use crate::ui::theme::{self, HoverTipExt};
use crate::ui::timeline;
use crate::ui::viewer::{self, ViewerState};

const MAX_FULL_CACHE_BYTES: usize = 512 * 1024 * 1024;
const MAX_THUMB_CACHE_ITEMS: usize = 600;

/// 窗口类型：主界面窗口（图库/内嵌看图）vs 独立看图窗口
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowKind {
    Main,
    StandaloneViewer,
}

fn upload_rgba_texture(
    ctx: &egui::Context,
    name: String,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Option<egui::TextureHandle> {
    if width == 0 || height == 0 {
        return None;
    }
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if rgba.len() < expected {
        return None;
    }
    let gpu_max = (ctx.input(|i| i.max_texture_side) as u32)
        .clamp(2048, crate::image_loader::MAX_SAFE_TEXTURE_EDGE);
    let color_img = if let Some(safe_edge) = crate::image_loader::compute_safe_display_edge(
        width,
        height,
        gpu_max,
        crate::image_loader::MAX_SAFE_TEXTURE_PIXELS,
    ) {
        let (nw, nh, scaled) =
            crate::image_loader::downscale_rgba_fast(width, height, rgba, safe_edge);
        egui::ColorImage::from_rgba_unmultiplied([nw as usize, nh as usize], &scaled)
    } else {
        egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba[..expected])
    };
    Some(ctx.load_texture(name, color_img, egui::TextureOptions::LINEAR))
}

fn spawn_new_viewer_window(path: &Path) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg(path).spawn();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibraryTab {
    Folders,
    Timeline,
}

enum CloudEvent {
    FileProgress(PathBuf, f32),
    FileDone(PathBuf),
    DirDone(PathBuf),
}

pub struct RuPicApp {
    hwnd: Option<isize>,
    window_kind: WindowKind,
    library_tab: LibraryTab,
    /// 仅在 Main 窗口有效：true 时强制回到欢迎主界面
    force_home: bool,
    /// 仅在 Main 窗口有效：true 时右下角整栏显示大图（也支持缩略图底栏）
    embedded_viewer: bool,
    centered_once: bool,
    theme_mode: ThemeMode,
    last_ipc_poll: std::time::Instant,

    device_scanner: DeviceScanner,
    timeline_records: Vec<PhotoRecord>,
    time_tree: timeline::TimeTreeState,
    was_scanning: bool,
    last_timeline_refresh: std::time::Instant,
    info_just_opened: bool,

    current_dir: Option<PathBuf>,
    dir_tree: browser::DirTreeState,
    folder_capped: bool,
    recursive_active: bool,

    files: Vec<PathBuf>,
    current_index: usize,
    current_page: usize,
    scroll_filmstrip_to_active: bool,

    cache: ImageCache,
    full_textures: HashMap<ImageKey, egui::TextureHandle>,
    thumb_textures: HashMap<PathBuf, egui::TextureHandle>,

    viewer: ViewerState,
    borderless: bool,
    fullscreen: bool,
    always_on_top: bool,
    show_filmstrip: bool,
    show_checkerboard: bool,
    filmstrip_dock: DockSide,
    gallery_layout: GalleryLayout,
    sort_by: SortBy,
    thumb_size: f32,
    show_dir_tree: bool,
    show_info: bool,
    show_settings: bool,
    recursive_default: bool,
    has_scanned_once: bool,
    filter_small_images: bool,
    min_image_edge: u32,
    min_image_kb: u64,
    filter_corrupt_images: bool,
    avoid_network_and_cloud: bool,
    allow_cloud_thumb_download: bool,
    custom_excluded_dirs: Vec<PathBuf>,
    wheel_switch_image: bool,
    enable_icc_color_mgmt: bool,
    language: crate::i18n::Language,
    auto_check_updates: bool,
    update_tx: crossbeam_channel::Sender<crate::updater::UpdateCheckResult>,
    update_rx: crossbeam_channel::Receiver<crate::updater::UpdateCheckResult>,
    available_update: Option<crate::updater::UpdateInfo>,
    update_status_msg: Option<String>,
    edit_session: Option<editor::EditSession>,
    startup_screen: StartupScreen,
    last_view: LastView,
    hidden_dirs: Vec<PathBuf>,
    custom_accent: Option<(u8, u8, u8)>,
    custom_palette: Vec<(u8, u8, u8)>,
    properties_path: Option<PathBuf>,
    selected_timeline_path: Option<PathBuf>,
    selected_paths: HashSet<PathBuf>,
    favorites: HashSet<PathBuf>,
    favorites_only: bool,
    selection_anchor: Option<PathBuf>,
    search_query: String,
    search_scope: SearchScope,
    focus_search: bool,
    files_from_search: bool,
    last_normal_size: Option<Vec2>,
    cloud_done_tx: crossbeam_channel::Sender<CloudEvent>,
    cloud_done_rx: crossbeam_channel::Receiver<CloudEvent>,
    downloading_files: HashMap<PathBuf, f32>,
    downloading_dirs: HashSet<PathBuf>,
    ai_profile: AiProfileConfig,
    ai_manager: AiVisionManager,
    ai_window_open: bool,
    ai_dock_right: bool,
    show_scan_prompt: bool,
    last_dir: Option<PathBuf>,
    recent_paths: Vec<PathBuf>,
    shell_status_msg: Option<String>,
    anim_key: Option<ImageKey>,
    anim_frame_idx: usize,
    anim_last_step: std::time::Instant,
    anim_texture: Option<egui::TextureHandle>,
    detail_tile: Option<(ImageKey, egui::TextureHandle, egui::Rect)>,
    toast_msg: Option<(String, std::time::Instant)>,
    dedup_state: dedup_window::DedupState,
    confirm_delete_dir: Option<PathBuf>,
}

impl RuPicApp {
    pub fn new(cc: &eframe::CreationContext<'_>, launch: LaunchMode) -> Self {
        let cfg = AppConfig::load();
        fonts::configure_fonts(&cc.egui_ctx);
        theme::init_system_accent();
        theme::set_custom_accent(&cc.egui_ctx, cfg.custom_accent);
        theme::set_theme_mode(&cc.egui_ctx, cfg.theme_mode);
        theme::apply_win11_rounded_corners(cc);

        #[cfg(target_os = "windows")]
        let hwnd = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            cc.window_handle().ok().and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                _ => None,
            })
        };
        #[cfg(not(target_os = "windows"))]
        let hwnd: Option<isize> = None;

        let mut app = Self {
            hwnd,
            window_kind: WindowKind::Main,
            library_tab: LibraryTab::Folders,
            force_home: false,
            embedded_viewer: false,
            centered_once: false,
            theme_mode: cfg.theme_mode,
            last_ipc_poll: std::time::Instant::now(),
            device_scanner: DeviceScanner::default(),
            timeline_records: Vec::new(),
            time_tree: timeline::TimeTreeState::default(),
            was_scanning: false,
            last_timeline_refresh: std::time::Instant::now(),
            info_just_opened: false,
            current_dir: None,
            dir_tree: browser::DirTreeState::default(),
            folder_capped: false,
            recursive_active: cfg.recursive_default,
            files: Vec::new(),
            current_index: 0,
            current_page: 0,
            scroll_filmstrip_to_active: false,
            cache: ImageCache::new(MAX_FULL_CACHE_BYTES, MAX_THUMB_CACHE_ITEMS),
            full_textures: HashMap::new(),
            thumb_textures: HashMap::new(),
            detail_tile: None,
            toast_msg: None,
            dedup_state: dedup_window::DedupState::default(),
            confirm_delete_dir: None,
            viewer: ViewerState::default(),
            borderless: false,
            fullscreen: false,
            always_on_top: false,
            show_filmstrip: true,
            show_checkerboard: false,
            filmstrip_dock: cfg.filmstrip_dock,
            gallery_layout: cfg.gallery_layout,
            sort_by: cfg.sort_by,
            thumb_size: cfg.thumb_size,
            show_dir_tree: cfg.show_dir_tree,
            show_info: false,
            show_settings: false,
            recursive_default: cfg.recursive_default,
            has_scanned_once: cfg.has_scanned_once,
            filter_small_images: cfg.filter_small_images,
            min_image_edge: cfg.min_image_edge,
            min_image_kb: cfg.min_image_kb,
            filter_corrupt_images: cfg.filter_corrupt_images,
            avoid_network_and_cloud: cfg.avoid_network_and_cloud,
            allow_cloud_thumb_download: cfg.allow_cloud_thumb_download,
            custom_excluded_dirs: cfg.custom_excluded_dirs,
            wheel_switch_image: cfg.wheel_switch_image,
            enable_icc_color_mgmt: cfg.enable_icc_color_mgmt,
            language: cfg.language,
            auto_check_updates: cfg.auto_check_updates,
            update_tx: {
                let (tx, _rx) = crossbeam_channel::unbounded();
                tx
            },
            update_rx: {
                let (_tx, rx) = crossbeam_channel::unbounded();
                rx
            },
            available_update: None,
            update_status_msg: None,
            edit_session: None,
            startup_screen: cfg.startup_screen,
            last_view: cfg.last_view,
            hidden_dirs: cfg.hidden_dirs,
            custom_accent: cfg.custom_accent,
            custom_palette: cfg.custom_palette,
            properties_path: None,
            selected_timeline_path: None,
            selected_paths: HashSet::new(),
            favorites: LibraryDb::open()
                .map(|db| db.load_favorites())
                .unwrap_or_default(),
            favorites_only: false,
            selection_anchor: None,
            search_query: String::new(),
            search_scope: SearchScope::CurrentFolder,
            focus_search: false,
            files_from_search: false,
            last_normal_size: None,
            cloud_done_tx: {
                let (tx, _rx) = crossbeam_channel::unbounded();
                tx
            },
            cloud_done_rx: {
                let (_tx, rx) = crossbeam_channel::unbounded();
                rx
            },
            downloading_files: HashMap::new(),
            downloading_dirs: HashSet::new(),
            ai_profile: AiProfileConfig::load(),
            ai_manager: AiVisionManager::default(),
            ai_window_open: false,
            ai_dock_right: true,
            show_scan_prompt: false,
            last_dir: cfg.last_dir,
            recent_paths: cfg.recent_paths,
            shell_status_msg: None,
            anim_key: None,
            anim_frame_idx: 0,
            anim_last_step: std::time::Instant::now(),
            anim_texture: None,
        };

        crate::i18n::set_language(app.language);
        crate::color_mgmt::set_icc_enabled(app.enable_icc_color_mgmt);
        crate::win_shell::set_allow_cloud_thumb_download(app.allow_cloud_thumb_download);
        device_scanner::set_repaint_ctx(cc.egui_ctx.clone());
        let (up_tx, up_rx) = crossbeam_channel::unbounded();
        app.update_tx = up_tx;
        app.update_rx = up_rx;
        if app.auto_check_updates && !matches!(launch, LaunchMode::File(_)) {
            crate::updater::spawn_check_update(app.update_tx.clone(), 2);
        }
        app.dir_tree.set_hidden_dirs(&app.hidden_dirs);
        let (cd_tx, cd_rx) = crossbeam_channel::unbounded();
        app.cloud_done_tx = cd_tx;
        app.cloud_done_rx = cd_rx;
        match launch {
            LaunchMode::Empty => {
                app.window_kind = WindowKind::Main;
                if let Ok(db) = LibraryDb::open() {
                    app.timeline_records = db.query_timeline(1_000_000);
                }
                device_scanner::ensure_watchers_started(app.scan_options());
                if app.has_scanned_once {
                    app.device_scanner.start_incremental_sync(app.scan_options());
                }
                match app.startup_screen {
                    StartupScreen::Home => {
                        app.library_tab = LibraryTab::Timeline;
                        app.force_home = true;
                    }
                    StartupScreen::Library => {
                        app.force_home = false;
                        if app.last_view == LastView::Folders {
                            app.library_tab = LibraryTab::Folders;
                            app.ensure_folder_loaded();
                        } else {
                            app.library_tab = LibraryTab::Timeline;
                        }
                    }
                    StartupScreen::Remember => match app.last_view {
                        LastView::Home => {
                            app.library_tab = LibraryTab::Timeline;
                            app.force_home = true;
                        }
                        LastView::Timeline => {
                            app.library_tab = LibraryTab::Timeline;
                            app.force_home = false;
                        }
                        LastView::Folders => {
                            app.library_tab = LibraryTab::Folders;
                            app.force_home = false;
                            app.ensure_folder_loaded();
                        }
                    },
                }
            }
            LaunchMode::File(path) => {
                app.window_kind = WindowKind::StandaloneViewer;
                app.open_file(path);
            }
            LaunchMode::Dir { path, recursive } => {
                app.window_kind = WindowKind::Main;
                app.library_tab = LibraryTab::Folders;
                app.folder_capped = true;
                let rec = recursive || app.recursive_default;
                app.open_dir_with_cap(path, rec, true);
            }
        }

        app
    }

    fn save_config(&self) {
        AppConfig {
            filmstrip_dock: self.filmstrip_dock,
            recursive_default: self.recursive_default,
            gallery_layout: self.gallery_layout,
            sort_by: self.sort_by,
            thumb_size: self.thumb_size,
            show_dir_tree: self.show_dir_tree,
            has_scanned_once: self.has_scanned_once,
            filter_small_images: self.filter_small_images,
            min_image_edge: self.min_image_edge,
            min_image_kb: self.min_image_kb,
            filter_corrupt_images: self.filter_corrupt_images,
            avoid_network_and_cloud: self.avoid_network_and_cloud,
            allow_cloud_thumb_download: self.allow_cloud_thumb_download,
            custom_excluded_dirs: self.custom_excluded_dirs.clone(),
            wheel_switch_image: self.wheel_switch_image,
            enable_icc_color_mgmt: self.enable_icc_color_mgmt,
            language: self.language,
            auto_check_updates: self.auto_check_updates,
            startup_screen: self.startup_screen,
            last_view: self.last_view,
            hidden_dirs: self.hidden_dirs.clone(),
            ai_endpoint: self.ai_profile.active_provider().endpoint.clone(),
            ai_model: self.ai_profile.active_provider().model.clone(),
            ai_api_key: self.ai_profile.active_provider().api_key.clone(),
            ai_auto_launch: self.ai_profile.active_provider().auto_launch,
            theme_mode: self.theme_mode,
            custom_accent: self.custom_accent,
            custom_palette: self.custom_palette.clone(),
            last_dir: self.last_dir.clone(),
            recent_paths: self.recent_paths.clone(),
        }
        .save();
    }

    fn record_recent(&mut self, path: &Path) {
        let p = path.to_path_buf();
        self.recent_paths.retain(|x| x != &p);
        self.recent_paths.insert(0, p);
        self.recent_paths.truncate(10);
        self.save_config();
    }

    fn scan_options(&self) -> device_scanner::ScanOptions {
        device_scanner::ScanOptions {
            filter_small_images: self.filter_small_images,
            min_image_bytes: self.min_image_kb * 1024,
            min_image_edge: self.min_image_edge,
            filter_corrupt_images: self.filter_corrupt_images,
            avoid_network_and_cloud: self.avoid_network_and_cloud,
            custom_excluded_dirs: self.custom_excluded_dirs.clone(),
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast_msg = Some((msg.into(), std::time::Instant::now()));
    }

    fn toggle_favorite(&mut self, path: &Path) {
        let now_fav = if self.favorites.contains(path) {
            self.favorites.remove(path);
            false
        } else {
            self.favorites.insert(path.to_path_buf());
            true
        };
        if let Ok(db) = LibraryDb::open() {
            db.set_favorite(path, now_fav);
        }
        if now_fav {
            self.show_toast(crate::i18n::t("已加入收藏", "Added to Favorites"));
        } else {
            self.show_toast(crate::i18n::t("已取消收藏", "Removed from Favorites"));
        }
    }

    fn matches_search(&self, path: &Path, query_lower: &str) -> bool {
        if query_lower.is_empty() {
            return true;
        }
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.to_lowercase().contains(query_lower))
        {
            return true;
        }
        self.ai_manager.matches_ocr_text(path, query_lower)
    }

    fn search_match_reason(&self, path: &Path, query_lower: &str) -> Option<String> {
        if query_lower.is_empty() {
            return None;
        }
        let name_hit = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.to_lowercase().contains(query_lower));
        let ocr_snip = self.ai_manager.ocr_match_snippet(path, query_lower);
        match (name_hit, ocr_snip) {
            (true, Some(snip)) => Some(format!(
                "{}: \"{snip}\"",
                crate::i18n::t("匹配文件名与 OCR", "Matched filename & OCR")
            )),
            (true, None) => Some(crate::i18n::t("匹配文件名", "Matched filename").to_owned()),
            (false, Some(snip)) => Some(format!(
                "{}: \"{snip}\"",
                crate::i18n::t("匹配 OCR", "Matched OCR")
            )),
            (false, None) => None,
        }
    }

    fn update_detail_tile(&mut self, ctx: &egui::Context, key: &ImageKey) {
        if self.edit_session.is_some() {
            self.detail_tile = None;
            return;
        }
        let Some(vis) = self.viewer.visible_norm_rect else {
            self.detail_tile = None;
            return;
        };
        let Some(img) = self.cache.get_full(&key.path, key.page) else {
            self.detail_tile = None;
            return;
        };
        if !img.has_detail_source() {
            self.detail_tile = None;
            return;
        }
        if let Some(t) = self.viewer.last_transform_at {
            if t.elapsed().as_millis() < 90 {
                ctx.request_repaint_after(std::time::Duration::from_millis(95));
                return;
            }
        }
        if let Some((ref dk, _, dr)) = self.detail_tile {
            let eps = 0.002;
            let covers = dk == key
                && dr.min.x <= vis.min.x + eps
                && dr.min.y <= vis.min.y + eps
                && dr.max.x >= vis.max.x - eps
                && dr.max.y >= vis.max.y - eps;
            let not_too_coarse =
                dr.width() <= vis.width() * 2.2 && dr.height() <= vis.height() * 2.2;
            if covers && not_too_coarse {
                return;
            }
        }
        let pad_x = (vis.width() * 0.08).max(0.01);
        let pad_y = (vis.height() * 0.08).max(0.01);
        let u0 = (vis.min.x - pad_x).clamp(0.0, 1.0);
        let v0 = (vis.min.y - pad_y).clamp(0.0, 1.0);
        let u1 = (vis.max.x + pad_x).clamp(0.0, 1.0);
        let v1 = (vis.max.y + pad_y).clamp(0.0, 1.0);
        if let Some((cw, ch, rgba, [cu0, cv0, cu1, cv1])) =
            img.decode_detail_region([u0, v0, u1, v1], 2048)
        {
            let color_img = egui::ColorImage::from_rgba_unmultiplied(
                [cw as usize, ch as usize],
                &rgba,
            );
            let handle =
                ctx.load_texture("rupic_detail_tile", color_img, egui::TextureOptions::LINEAR);
            self.detail_tile = Some((
                key.clone(),
                handle,
                egui::Rect::from_min_max(egui::pos2(cu0, cv0), egui::pos2(cu1, cv1)),
            ));
        }
    }

    fn sync_timeline_embedded_viewer(&mut self) {
        let q = self.search_query.to_lowercase();
        let list: Vec<PathBuf> = self
            .timeline_records
            .iter()
            .filter(|r| self.time_tree.matches(r.taken_ts) && self.matches_search(&r.path, &q))
            .map(|r| r.path.clone())
            .collect();
        self.files = list;
        self.current_index = 0;
        self.current_page = 0;
        self.edit_session = None;
        self.detail_tile = None;
        self.viewer.reset_view();
        self.scroll_filmstrip_to_active = true;
        if let Some(first) = self.files.first().cloned() {
            self.selected_timeline_path = Some(first);
            self.cache.prefetch_window(&self.files, 0, 0);
        } else {
            self.selected_timeline_path = None;
        }
    }

    fn request_full_scan(&mut self) {
        if !self.has_scanned_once {
            self.show_scan_prompt = true;
            return;
        }
        let opts = self.scan_options();
        self.library_tab = LibraryTab::Timeline;
        self.device_scanner.start_full_scan(opts.clone());
        device_scanner::ensure_watchers_started(opts);
    }

    fn open_file(&mut self, path: PathBuf) {
        let dir = path.parent().map(PathBuf::from);
        let mut files = dir
            .as_deref()
            .map(|d| scanner::scan_directory(d, false))
            .unwrap_or_default();

        let idx = if let Some(pos) = files.iter().position(|p| p == &path) {
            pos
        } else {
            files.insert(0, path);
            0
        };

        self.current_dir = dir.clone();
        if let Some(ref d) = dir {
            self.dir_tree.set_root(d.clone());
        }
        self.recursive_active = false;
        self.record_recent(&files[idx].clone());
        if let Some(d) = dir {
            self.last_dir = Some(d);
            self.save_config();
        }

        self.files = files;
        self.current_index = idx;
        self.current_page = 0;
        self.viewer.reset_view();
        self.edit_session = None;
        self.scroll_filmstrip_to_active = true;
        self.thumb_textures.clear();
        self.cache.request_thumb(&self.files[idx]);
        self.cache.prefetch_window(&self.files, self.current_index, 0);
    }

    fn open_dir(&mut self, path: PathBuf, recursive: bool) {
        self.open_dir_with_cap(path, recursive, self.folder_capped);
    }

    fn open_dir_with_cap(&mut self, path: PathBuf, recursive: bool, capped: bool) {
        self.folder_capped = capped;
        if capped {
            self.dir_tree.set_root(path.clone());
        } else {
            self.dir_tree.set_uncapped(&path);
        }
        self.files = scanner::scan_directory(&path, recursive);
        scanner::sort_files(&mut self.files, self.sort_by);
        self.current_dir = Some(path.clone());
        self.recursive_active = recursive;
        self.last_dir = Some(path.clone());
        self.record_recent(&path);

        self.embedded_viewer = false;
        self.files_from_search = false;
        self.edit_session = None;
        self.current_index = 0;
        self.current_page = 0;
        self.viewer.reset_view();
        self.scroll_filmstrip_to_active = true;
        self.thumb_textures.clear();
        if !self.files.is_empty() {
            self.cache.prefetch_window(&self.files, 0, 0);
        }
    }

    fn select_dir_in_tree(&mut self, path: PathBuf) {
        self.files = scanner::scan_directory(&path, self.recursive_active);
        scanner::sort_files(&mut self.files, self.sort_by);
        self.current_dir = Some(path);
        self.embedded_viewer = false;
        self.files_from_search = false;
        self.edit_session = None;
        self.current_index = 0;
        self.current_page = 0;
        self.viewer.reset_view();
        self.scroll_filmstrip_to_active = true;
        self.thumb_textures.clear();
        if !self.files.is_empty() {
            self.cache.prefetch_window(&self.files, 0, 0);
        }
    }

    fn pick_file_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter(crate::i18n::t("图片文件", "Images"), scanner::SUPPORTED_EXTENSIONS)
            .pick_file()
        {
            self.record_recent(&path);
            spawn_new_viewer_window(&path);
        }
    }

    fn pick_folder_dialog(&mut self) {
        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
            self.open_dir_with_cap(dir, self.recursive_default, false);
        }
    }

    /// 从时间线切至文件夹视图时，若尚未打开文件夹则自动定位到图库中图片最多的目录
    fn ensure_folder_loaded(&mut self) {
        if self.current_dir.is_some() {
            return;
        }
        if let Some(d) = self.last_dir.clone() {
            if d.is_dir() {
                self.open_dir_with_cap(d, self.recursive_default, false);
                return;
            }
        }
        let mut counts: HashMap<PathBuf, usize> = HashMap::new();
        for rec in &self.timeline_records {
            if rec.dir.is_dir() {
                *counts.entry(rec.dir.clone()).or_insert(0) += 1;
            }
        }
        if let Some((best_dir, _)) = counts.into_iter().max_by_key(|(_, c)| *c) {
            self.open_dir_with_cap(best_dir, self.recursive_default, false);
        }
    }

    fn go_to(&mut self, index: usize) {
        if self.files.is_empty() {
            return;
        }
        let next = index.min(self.files.len() - 1);
        if next != self.current_index {
            self.current_index = next;
            self.current_page = 0;
            self.edit_session = None;
            self.viewer.reset_view();
            self.scroll_filmstrip_to_active = true;
            self.cache
                .prefetch_window(&self.files, self.current_index, 0);
        }
    }

    fn toggle_edit_mode(&mut self, ctx: &egui::Context) {
        if self.edit_session.is_some() {
            self.edit_session = None;
            return;
        }
        let Some(path) = self.files.get(self.current_index).cloned() else {
            return;
        };
        if let Some(img) = self.cache.get_full(&path, self.current_page) {
            self.viewer.rotate_steps = 0;
            self.viewer.flip_h = false;
            self.viewer.flip_v = false;
            self.viewer.reset_view();
            self.edit_session = Some(editor::EditSession::new(
                ctx,
                path,
                img.width,
                img.height,
                img.rgba.clone(),
            ));
        }
    }

    fn step_image(&mut self, delta: isize) {
        if self.files.is_empty() {
            return;
        }
        let len = self.files.len() as isize;
        let target = (self.current_index as isize + delta).rem_euclid(len) as usize;
        self.go_to(target);
    }

    fn is_viewing_image(&self) -> bool {
        self.window_kind == WindowKind::StandaloneViewer || self.embedded_viewer
    }

    fn toggle_borderless(&mut self) {
        if self.window_kind == WindowKind::StandaloneViewer {
            self.borderless = !self.borderless;
        }
    }

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        self.fullscreen = !self.fullscreen;
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
    }

    fn toggle_always_on_top(&mut self, ctx: &egui::Context) {
        self.always_on_top = !self.always_on_top;
        let level = if self.always_on_top {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
    }

    fn handle_window_resize(&self, ctx: &egui::Context) {
        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if self.fullscreen || is_max {
            return;
        }

        let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
            return;
        };
        let rect = ctx.screen_rect();
        let margin = 6.0_f32;
        let left = pos.x - rect.left() <= margin;
        let right = rect.right() - pos.x <= margin;
        let top = pos.y - rect.top() <= margin;
        let bottom = rect.bottom() - pos.y <= margin;

        // 避开右上角窗口控制按钮区域，防止点击最小化/最大化/关闭误触发缩放
        if top && pos.x > rect.right() - 240.0 {
            return;
        }

        let dir = match (left, right, top, bottom) {
            (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
            (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
            (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
            (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
            (true, _, _, _) => Some((ResizeDirection::West, CursorIcon::ResizeHorizontal)),
            (_, true, _, _) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
            (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeVertical)),
            (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
            _ => None,
        };

        if let Some((resize_dir, cursor)) = dir {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(resize_dir));
            }
        }
    }

    fn copy_image_file_to_clipboard(&self, path: &Path) {
        if let Some(img) = self.cache.get_full(path, 0) {
            let _ = crate::win_shell::copy_image_to_clipboard(img.width, img.height, &img.rgba);
            return;
        }
        let owned = path.to_path_buf();
        std::thread::spawn(move || {
            if let Ok(decoded) = crate::image_loader::load_image(&owned, 0) {
                let _ = crate::win_shell::copy_image_to_clipboard(
                    decoded.width,
                    decoded.height,
                    &decoded.rgba,
                );
            }
        });
    }

    fn delete_image(&mut self, path: &Path) {
        if crate::win_shell::delete_to_recycle_bin(path).is_ok() {
            if let Ok(db) = LibraryDb::open() {
                db.remove_path(path);
            }
            self.cache.invalidate_path(path);
            self.selected_paths.remove(path);
            self.timeline_records.retain(|r| r.path != path);
            if let Some(pos) = self.files.iter().position(|p| p == path) {
                self.files.remove(pos);
                if self.files.is_empty() {
                    self.current_index = 0;
                    self.embedded_viewer = false;
                } else {
                    self.current_index = pos.min(self.files.len() - 1);
                    self.viewer.reset_view();
                    self.scroll_filmstrip_to_active = true;
                    self.cache
                        .prefetch_window(&self.files, self.current_index, 0);
                }
            }
            self.detail_tile = None;
            if self.anim_key.as_ref().is_some_and(|k| k.path == path) {
                self.anim_key = None;
                self.anim_texture = None;
            }
            self.thumb_textures.remove(path);
            self.full_textures.retain(|k, _| k.path != path);
        }
    }

    fn unique_dest_path(dest_dir: &Path, src: &Path) -> PathBuf {
        let fname = src.file_name().unwrap_or_default();
        let candidate = dest_dir.join(fname);
        if !candidate.exists() {
            return candidate;
        }
        let stem = src
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("image");
        let ext = src.extension().and_then(|e| e.to_str());
        for i in 1..10000 {
            let name = match ext {
                Some(e) => format!("{stem}_{i}.{e}"),
                None => format!("{stem}_{i}"),
            };
            let p = dest_dir.join(name);
            if !p.exists() {
                return p;
            }
        }
        candidate
    }

    fn move_images_to_folder(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let Some(dest_dir) = rfd::FileDialog::new().pick_folder() else {
            return;
        };
        let mut moved = 0usize;
        let db = LibraryDb::open().ok();
        for src in paths {
            if src.parent() == Some(dest_dir.as_path()) {
                continue;
            }
            let dst = Self::unique_dest_path(&dest_dir, &src);
            let ok = if std::fs::rename(&src, &dst).is_ok() {
                true
            } else if let Ok(src_len) = std::fs::metadata(&src).map(|m| m.len()) {
                if std::fs::copy(&src, &dst).is_ok()
                    && std::fs::metadata(&dst).is_ok_and(|m| m.len() == src_len)
                {
                    let _ = std::fs::remove_file(&src);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if ok {
                moved += 1;
                let was_fav = self.favorites.remove(&src);
                if was_fav {
                    self.favorites.insert(dst.clone());
                }
                if let Some(ref db) = db {
                    db.remove_path(&src);
                    if was_fav {
                        db.set_favorite(&src, false);
                        db.set_favorite(&dst, true);
                    }
                }
                self.cache.invalidate_path(&src);
                self.selected_paths.remove(&src);
                self.timeline_records.retain(|r| r.path != src);
                if let Some(pos) = self.files.iter().position(|p| p == &src) {
                    self.files.remove(pos);
                    if self.files.is_empty() {
                        self.current_index = 0;
                        self.embedded_viewer = false;
                    } else {
                        self.current_index = pos.min(self.files.len() - 1);
                    }
                }
                self.thumb_textures.remove(&src);
                self.full_textures.retain(|k, _| k.path != src);
            }
        }
        self.dir_tree.reprobe_dir(&dest_dir);
        if moved > 0 {
            self.show_toast(format!(
                "{} {} {}",
                crate::i18n::t("已移动", "Moved"),
                moved,
                crate::i18n::t("张图片", "images")
            ));
        }
    }

    fn delete_selected_images(&mut self) {
        let targets: Vec<PathBuf> = self.selected_paths.drain().collect();
        self.selection_anchor = None;
        for p in targets {
            self.delete_image(&p);
        }
    }

    fn apply_gallery_selection(
        &mut self,
        ordered: &[PathBuf],
        clicked: PathBuf,
        ctrl: bool,
        shift: bool,
    ) {
        if shift {
            if let Some(ref anchor) = self.selection_anchor {
                if let (Some(a), Some(b)) = (
                    ordered.iter().position(|p| p == anchor),
                    ordered.iter().position(|p| p == &clicked),
                ) {
                    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                    if !ctrl {
                        self.selected_paths.clear();
                    }
                    for p in &ordered[lo..=hi] {
                        self.selected_paths.insert(p.clone());
                    }
                    return;
                }
            }
        }
        if ctrl {
            if !self.selected_paths.remove(&clicked) {
                self.selected_paths.insert(clicked.clone());
            }
            self.selection_anchor = Some(clicked);
        } else {
            self.selected_paths.clear();
            self.selected_paths.insert(clicked.clone());
            self.selection_anchor = Some(clicked);
        }
    }

    fn open_ai_vision(&mut self, paths: Vec<PathBuf>, _force: bool) {
        if paths.is_empty() {
            return;
        }
        self.ai_window_open = true;
        if paths.len() > 1 {
            self.ai_manager.pending_paths = paths;
            self.ai_manager.status = if crate::i18n::is_english() {
                format!("{} image(s) selected, click 'Start OCR'", self.ai_manager.pending_paths.len())
            } else {
                format!("已选 {} 张图片，点击「开始识别」", self.ai_manager.pending_paths.len())
            };
        } else {
            self.ai_manager.pending_paths.clear();
            let active_model = self.ai_profile.active_provider().model.clone();
            let has_cache = self
                .ai_manager
                .results_cache
                .contains_key(&(paths[0].clone(), active_model));
            self.ai_manager.status = if has_cache {
                crate::i18n::t("已加载缓存结果", "Cached result loaded").to_owned()
            } else {
                crate::i18n::t("待机", "Idle").to_owned()
            };
        }
    }

    fn spawn_cloud_download(&mut self, path: &Path) {
        let owned = path.to_path_buf();
        if self.downloading_files.contains_key(&owned) {
            return;
        }
        self.downloading_files.insert(owned.clone(), 0.05);
        let tx = self.cloud_done_tx.clone();
        std::thread::spawn(move || {
            let p_tx = tx.clone();
            let p_path = owned.clone();
            let res = crate::win_shell::hydrate_cloud_file_with_progress(&owned, |prog| {
                let _ = p_tx.send(CloudEvent::FileProgress(p_path.clone(), prog));
            });
            if res.is_ok() {
                let _ = tx.send(CloudEvent::FileDone(owned));
            } else {
                let _ = tx.send(CloudEvent::FileDone(owned));
            }
        });
    }

    fn spawn_cloud_dir_download(&mut self, dir: PathBuf) {
        if !self.downloading_dirs.insert(dir.clone()) {
            return;
        }
        let tx = self.cloud_done_tx.clone();
        std::thread::spawn(move || {
            let files: Vec<PathBuf> = crate::scanner::scan_directory(&dir, false)
                .into_iter()
                .filter(|p| crate::win_shell::is_cloud_placeholder(p))
                .collect();
            for p in files {
                let p_tx = tx.clone();
                let p_clone = p.clone();
                let _ = p_tx.send(CloudEvent::FileProgress(p_clone.clone(), 0.05));
                let _ = crate::win_shell::hydrate_cloud_file_with_progress(&p, |prog| {
                    let _ = p_tx.send(CloudEvent::FileProgress(p_clone.clone(), prog));
                });
                let _ = tx.send(CloudEvent::FileDone(p));
            }
            let _ = tx.send(CloudEvent::DirDone(dir));
        });
    }

    fn handle_canvas_action(
        &mut self,
        ctx: &egui::Context,
        ca: viewer::CanvasAction,
        active_path: Option<&PathBuf>,
    ) {
        if ca.wheel_step != 0 {
            self.step_image(ca.wheel_step);
        }
        if let Some(p) = active_path {
            if ca.open_new_window {
                spawn_new_viewer_window(p);
            }
            if ca.copy_path {
                ctx.copy_text(p.to_string_lossy().into_owned());
            }
            if ca.copy_image {
                if let Some(img) = self.cache.get_full(p, self.current_page) {
                    let _ = crate::win_shell::copy_image_to_clipboard(
                        img.width,
                        img.height,
                        &img.rgba,
                    );
                }
            }
            if ca.reveal_in_explorer {
                crate::win_shell::reveal_in_explorer(p);
            }
            if ca.download_cloud {
                self.spawn_cloud_download(p);
            }
            if let Some(prov_idx) = ca.ai_vision {
                self.ai_profile.active_provider_idx = prov_idx;
                self.ai_profile.save();
                self.open_ai_vision(vec![p.clone()], false);
            }
            if ca.show_properties {
                self.properties_path = Some(p.clone());
                self.show_info = true;
                self.info_just_opened = true;
            }
            if ca.set_wallpaper {
                let _ = crate::win_shell::set_as_wallpaper(p);
            }
            if ca.toggle_favorite {
                self.toggle_favorite(p);
            }
            if ca.move_to_folder {
                let owned = p.clone();
                self.move_images_to_folder(vec![owned]);
            }
            if ca.delete_to_recycle_bin {
                let owned = p.clone();
                self.delete_image(&owned);
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // 搜索框等文本输入获得焦点时，拦截所有全局快捷键（防止输入字母触发热键/丢失焦点/回车误开图）
        if ctx.wants_keyboard_input() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                self.search_query.clear();
                ctx.memory_mut(|m| m.surrender_focus(egui::Id::new("rupic_search_box")));
            }
            return;
        }

        if self.edit_session.is_some() {
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Z)) {
                if let Some(ref mut s) = self.edit_session {
                    s.undo(ctx);
                }
            }
            if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Y)) {
                if let Some(ref mut s) = self.edit_session {
                    s.redo(ctx);
                }
            }
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                let clear_tool = self
                    .edit_session
                    .as_ref()
                    .is_some_and(|s| s.tool != editor::EditTool::None);
                if clear_tool {
                    if let Some(ref mut s) = self.edit_session {
                        s.clear_draft();
                        s.tool = editor::EditTool::None;
                    }
                } else {
                    self.edit_session = None;
                }
            }
            return;
        }

        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Comma)) {
            self.show_settings = !self.show_settings;
        }
        if ctx.input(|i| i.key_pressed(Key::F) || i.key_pressed(Key::F11)) {
            self.toggle_fullscreen(ctx);
        }
        if self.window_kind == WindowKind::Main && ctx.input(|i| i.key_pressed(Key::P)) {
            self.toggle_always_on_top(ctx);
        }
        if self.is_viewing_image() && ctx.input(|i| i.key_pressed(Key::I)) {
            self.show_info = !self.show_info;
            if self.show_info {
                self.info_just_opened = true;
            }
        }

        if self.window_kind == WindowKind::Main && !self.force_home && !self.is_viewing_image() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::F)) {
                self.focus_search = true;
            }
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::A)) {
                let q = self.search_query.to_lowercase();
                self.selected_paths.clear();
                if self.library_tab == LibraryTab::Timeline {
                    for rec in &self.timeline_records {
                        if self.time_tree.matches(rec.taken_ts)
                            && self.matches_search(&rec.path, &q)
                        {
                            self.selected_paths.insert(rec.path.clone());
                        }
                    }
                } else {
                    for p in &self.files {
                        if q.is_empty()
                            || p.file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.to_ascii_lowercase().contains(&q))
                        {
                            self.selected_paths.insert(p.clone());
                        }
                    }
                }
            }
            if !self.selected_paths.is_empty() && ctx.input(|i| i.key_pressed(Key::Delete)) {
                self.delete_selected_images();
            }
        }

        if self.window_kind == WindowKind::Main && !self.force_home && self.show_dir_tree {
            let up = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowUp));
            let down = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::ArrowDown));
            let step = if up {
                Some(-1)
            } else if down {
                Some(1)
            } else {
                None
            };
            if let Some(delta) = step {
                match self.library_tab {
                    LibraryTab::Folders => {
                        let cur = self.current_dir.clone();
                        if let Some(next_dir) = self.dir_tree.step_selection(cur.as_ref(), delta) {
                            self.select_dir_in_tree(next_dir);
                        }
                    }
                    LibraryTab::Timeline => {
                        if self.time_tree.step_selection(delta) && self.embedded_viewer {
                            self.sync_timeline_embedded_viewer();
                        }
                    }
                }
            }
        }

        if self.is_viewing_image() {
            if ctx.input(|i| i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::PageDown)) {
                self.step_image(1);
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::PageUp)) {
                self.step_image(-1);
            }
            if ctx.input(|i| i.key_pressed(Key::T)) {
                self.show_filmstrip = !self.show_filmstrip;
            }
            if self.window_kind == WindowKind::StandaloneViewer
                && ctx.input(|i| i.key_pressed(Key::B))
            {
                self.toggle_borderless();
            }
            if ctx.input(|i| i.key_pressed(Key::R)) {
                if ctx.input(|i| i.modifiers.shift) {
                    self.viewer.rotate_ccw();
                } else {
                    self.viewer.rotate_cw();
                }
            }
            if ctx.input(|i| i.key_pressed(Key::H)) {
                self.viewer.flip_h = !self.viewer.flip_h;
            }
            if ctx.input(|i| i.key_pressed(Key::V)) {
                self.viewer.flip_v = !self.viewer.flip_v;
            }
            if ctx.input(|i| i.key_pressed(Key::C)) {
                self.show_checkerboard = !self.show_checkerboard;
            }
            if ctx.input(|i| i.key_pressed(Key::Delete)) {
                if let Some(p) = self.files.get(self.current_index).cloned() {
                    self.delete_image(&p);
                }
            }
            if ctx.input(|i| i.key_pressed(Key::Num0)) {
                self.viewer.reset_view();
            }
            if ctx.input(|i| i.key_pressed(Key::Num1)) {
                self.viewer.set_actual_size();
            }
            if ctx.input(|i| i.key_pressed(Key::OpenBracket)) && self.current_page > 0 {
                self.current_page -= 1;
                if let Some(p) = self.files.get(self.current_index) {
                    self.cache
                        .request_full_with_priority(p, self.current_page, true);
                }
            }
            if ctx.input(|i| i.key_pressed(Key::CloseBracket)) {
                if let Some(p) = self.files.get(self.current_index) {
                    if let Some(img) = self.cache.get_full(p, self.current_page) {
                        if self.current_page + 1 < img.page_count {
                            self.current_page += 1;
                            self.cache
                                .request_full_with_priority(p, self.current_page, true);
                        }
                    }
                }
            }
            if self.embedded_viewer && ctx.input(|i| i.key_pressed(Key::Backspace)) {
                self.embedded_viewer = false;
            }
        } else if ctx.input(|i| i.key_pressed(Key::Enter)) {
            let has_visible = if !self.search_query.is_empty() {
                let q = self.search_query.to_lowercase();
                if self.library_tab == LibraryTab::Timeline {
                    self.timeline_records.iter().any(|r| {
                        (self.search_scope == SearchScope::WholeLibrary
                            || self.time_tree.matches(r.taken_ts))
                            && self.matches_search(&r.path, &q)
                    })
                } else if self.search_scope == SearchScope::WholeLibrary {
                    self.timeline_records
                        .iter()
                        .any(|r| self.matches_search(&r.path, &q))
                } else {
                    self.files.iter().any(|p| {
                        p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.to_ascii_lowercase().contains(&q))
                    })
                }
            } else {
                !self.files.is_empty()
            };
            if has_visible && !self.files.is_empty() {
                self.embedded_viewer = true;
                self.viewer.reset_view();
                self.cache
                    .prefetch_window(&self.files, self.current_index, self.current_page);
            }
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.show_settings {
                self.show_settings = false;
            } else if self.embedded_viewer {
                self.embedded_viewer = false;
            } else if self.fullscreen {
                self.toggle_fullscreen(ctx);
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if let Some(first) = dropped.into_iter().next() {
            if first.is_dir() {
                self.window_kind = WindowKind::Main;
                self.open_dir(first, self.recursive_default);
            } else if first.is_file() {
                if self.window_kind == WindowKind::StandaloneViewer {
                    self.open_file(first);
                } else {
                    self.record_recent(&first);
                    spawn_new_viewer_window(&first);
                }
            }
        }
    }

    fn ensure_active_texture(
        &mut self,
        ctx: &egui::Context,
    ) -> Option<(ImageKey, egui::TextureHandle)> {
        let path = self.files.get(self.current_index)?.clone();
        let key = ImageKey {
            path: path.clone(),
            page: self.current_page,
        };
        let img = self.cache.get_full(&path, self.current_page)?;
        // 动图 GIF/WebP 多帧播放支持
        if img.frames.len() > 1 {
            if self.anim_key.as_ref() != Some(&key) {
                self.anim_key = Some(key.clone());
                self.anim_frame_idx = 0;
                self.anim_last_step = std::time::Instant::now();
                self.anim_texture = upload_rgba_texture(
                    ctx,
                    format!("anim:{}:{}", path.display(), self.current_page),
                    img.width,
                    img.height,
                    &img.frames[0].0,
                );
            }
            let delay_ms = img.frames[self.anim_frame_idx].1;
            let elapsed = self.anim_last_step.elapsed().as_millis() as u64;
            if elapsed >= delay_ms as u64 {
                self.anim_frame_idx = (self.anim_frame_idx + 1) % img.frames.len();
                self.anim_last_step = std::time::Instant::now();
                let ci = egui::ColorImage::from_rgba_unmultiplied(
                    [img.width as usize, img.height as usize],
                    &img.frames[self.anim_frame_idx].0,
                );
                if let Some(ref mut tex) = self.anim_texture {
                    tex.set(ci, egui::TextureOptions::LINEAR);
                }
            }
            let next_delay = img.frames[self.anim_frame_idx].1 as u64;
            ctx.request_repaint_after(std::time::Duration::from_millis(next_delay.max(16)));
            if let Some(ref tex) = self.anim_texture {
                return Some((key, tex.clone()));
            }
        }

        if let Some(tex) = self.full_textures.get(&key) {
            return Some((key, tex.clone()));
        }

        let tex = upload_rgba_texture(
            ctx,
            format!("full:{}:{}", path.display(), self.current_page),
            img.width,
            img.height,
            &img.rgba,
        )?;

        if self.full_textures.len() >= 8 {
            if let Some(evict_key) = self
                .full_textures
                .keys()
                .filter(|k| *k != &key)
                .max_by_key(|k| {
                    self.files
                        .iter()
                        .position(|p| p == &k.path)
                        .map_or(usize::MAX, |pos| pos.abs_diff(self.current_index))
                })
                .cloned()
            {
                self.full_textures.remove(&evict_key);
            }
        }
        self.full_textures.insert(key.clone(), tex.clone());
        Some((key, tex))
    }

    fn preupload_neighbor_texture(&mut self, ctx: &egui::Context) {
        if self.files.is_empty() {
            return;
        }
        let len = self.files.len() as isize;
        for off in [1isize, -1] {
            let idx = self.current_index as isize + off;
            if idx < 0 || idx >= len {
                continue;
            }
            let path = &self.files[idx as usize];
            let key = ImageKey {
                path: path.clone(),
                page: 0,
            };
            if self.full_textures.contains_key(&key) {
                continue;
            }
            if let Some(img) = self.cache.get_full(path, 0) {
                if (img.width as u64).saturating_mul(img.height as u64)
                    > crate::image_loader::MAX_SAFE_TEXTURE_PIXELS
                {
                    continue;
                }
                let Some(tex) = upload_rgba_texture(
                    ctx,
                    format!("full:{}:0", path.display()),
                    img.width,
                    img.height,
                    &img.rgba,
                ) else {
                    continue;
                };
                if self.full_textures.len() >= 8 {
                    let active_path = self.files.get(self.current_index);
                    if let Some(evict_key) = self
                        .full_textures
                        .keys()
                        .filter(|k| Some(&k.path) != active_path && *k != &key)
                        .max_by_key(|k| {
                            self.files
                                .iter()
                                .position(|p| p == &k.path)
                                .map_or(usize::MAX, |pos| pos.abs_diff(self.current_index))
                        })
                        .cloned()
                    {
                        self.full_textures.remove(&evict_key);
                    }
                }
                self.full_textures.insert(key, tex);
                break;
            }
        }
    }

    /// 顶部标题栏：
    /// - 主界面窗口右上角仅 2 图标：[打开] [置顶]
    /// - 独立看图窗口右上角仅 2 图标：[编辑] [信息]
    fn show_header_bar(&mut self, parent_ui: &mut egui::Ui, ctx: &egui::Context) {
        let frame = egui::Frame::new()
            .fill(theme::bg_surface())
            .inner_margin(Margin::symmetric(14, 9));

        egui::TopBottomPanel::top("rupic_header_bar")
            .frame(frame)
            .show_inside(parent_ui, |ui| {
                ui.style_mut().interaction.selectable_labels = false;
                let bar_rect = ui.max_rect();
                let drag_rect = egui::Rect::from_min_max(
                    bar_rect.min,
                    egui::pos2((bar_rect.right() - 240.0).max(bar_rect.left()), bar_rect.bottom()),
                );
                let drag = ui.interact(
                    drag_rect,
                    egui::Id::new("header_drag"),
                    Sense::click_and_drag(),
                );
                if drag.double_clicked() {
                    if let Some(hwnd) = self.hwnd {
                        crate::win_shell::toggle_maximize_window(hwnd);
                    } else {
                        let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                    }
                } else if drag.dragged_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }

                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::hover());
                    icons::paint_rupic_logo(ui.painter(), icon_rect);

                    ui.add_space(4.0);

                    if self.is_viewing_image() {
                        if let Some(path) = self.files.get(self.current_index) {
                            let name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or_else(|| crate::i18n::t("未命名", "Untitled"));
                            let meta_line = if let Some(d) =
                                self.cache.get_full(path, self.current_page)
                            {
                                let mut parts = vec![
                                    d.format_name.clone(),
                                    theme::format_bytes(d.file_size),
                                    format!("{} × {}", d.orig_width, d.orig_height),
                                ];
                                if let Some(ref dt) = d.modified_display {
                                    parts.push(dt.clone());
                                }
                                if d.page_count > 1 {
                                    parts.push(format!(
                                        "{} {}/{}", crate::i18n::t("页", "Page"),
                                        d.current_page + 1,
                                        d.page_count
                                    ));
                                }
                                parts.join(" · ")
                            } else {
                                let size = std::fs::metadata(path)
                                    .map(|m| theme::format_bytes(m.len()))
                                    .unwrap_or_default();
                                if size.is_empty() {
                                    crate::i18n::t("正在读取...", "Loading...").to_owned()
                                } else {
                                    format!("{size} · {}", crate::i18n::t("正在载入...", "Loading..."))
                                }
                            };

                            let max_meta_w = (ui.available_width() - 220.0).max(80.0);
                            ui.allocate_ui(Vec2::new(max_meta_w, 32.0), |ui| {
                                ui.set_max_width(max_meta_w);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(name)
                                                .size(13.5)
                                                .strong()
                                                .color(theme::text_primary()),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_tip(name);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(meta_line)
                                                .size(11.0)
                                                .color(theme::text_muted()),
                                        )
                                        .truncate(),
                                    );
                                });
                            });
                        }
                    } else if self.window_kind == WindowKind::Main && !self.force_home {
                        ui.label(
                            egui::RichText::new(crate::i18n::t("图库", "Library"))
                                .size(15.0)
                                .strong()
                                .color(theme::text_primary()),
                        );
                    } else {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                            ui.label(
                                egui::RichText::new("RuPic")
                                    .size(14.0)
                                    .strong()
                                    .color(theme::text_primary()),
                            );
                            ui.label(
                                egui::RichText::new(crate::i18n::t("极速原生看图器", "Fast Native Image Viewer"))
                                    .size(11.0)
                                    .color(theme::text_muted()),
                            );
                        });
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);

                        if icons::win_close_button(ui)
                            .on_hover_tip(crate::i18n::t("关闭 (Esc)", "Close (Esc)"))
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        let is_max = self
                            .hwnd
                            .map(crate::win_shell::is_window_maximized)
                            .unwrap_or_else(|| ctx.input(|i| i.viewport().maximized.unwrap_or(false)));
                        if icons::win_max_button(ui, is_max)
                            .on_hover_tip(if is_max {
                                crate::i18n::t("向下还原", "Restore")
                            } else {
                                crate::i18n::t("最大化", "Maximize")
                            })
                            .clicked()
                        {
                            if let Some(hwnd) = self.hwnd {
                                crate::win_shell::toggle_maximize_window(hwnd);
                            } else {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                                if is_max {
                                    if let Some(sz) = self.last_normal_size {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(sz));
                                    }
                                }
                            }
                        }
                        if icons::win_min_button(ui)
                            .on_hover_tip(crate::i18n::t("最小化", "Minimize"))
                            .clicked()
                        {
                            if let Some(hwnd) = self.hwnd {
                                crate::win_shell::minimize_window(hwnd);
                            } else {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                            }
                        }

                        ui.add_space(6.0);
                        let (sep_rect, _) =
                            ui.allocate_exact_size(Vec2::new(1.0, 16.0), Sense::hover());
                        ui.painter()
                            .rect_filled(sep_rect, CornerRadius::ZERO, theme::border_subtle());
                        ui.add_space(6.0);

                        match self.window_kind {
                            WindowKind::Main => {
                                // 主界面窗口：三个竖点（菜单：设置 / 扫描）、置顶、打开
                                let more_resp = icons::more_menu_button(ui, self.show_settings)
                                    .on_hover_tip(crate::i18n::t("更多", "More"));
                                let more_popup = ui.make_persistent_id("rupic_more_popup");
                                if more_resp.clicked() {
                                    ui.memory_mut(|m| m.toggle_popup(more_popup));
                                }
                                egui::popup_below_widget(
                                    ui,
                                    more_popup,
                                    &more_resp,
                                    egui::PopupCloseBehavior::CloseOnClick,
                                    |ui| {
                                        ui.set_min_width(136.0);
                                        if ui.button(crate::i18n::t("回到 RuPic 主界面", "Back to Home")).clicked() {
                                            self.recent_paths = AppConfig::load().recent_paths;
                                            self.force_home = true;
                                            self.embedded_viewer = false;
                                            self.last_view = LastView::Home;
                                            self.save_config();
                                        }
                                        if ui.button(crate::i18n::tr(crate::i18n::Tr::Settings)).clicked() {
                                            self.show_settings = true;
                                        }
                                        if ui
                                            .button(crate::i18n::t(
                                                "清理相同/相似图片",
                                                "Clean Duplicates & Similar",
                                            ))
                                            .clicked()
                                        {
                                            self.dedup_state.open = true;
                                        }
                                        let scanning = self
                                            .device_scanner
                                            .is_running
                                            .load(std::sync::atomic::Ordering::Relaxed);
                                        if scanning {
                                            let paused = self
                                                .device_scanner
                                                .is_paused
                                                .load(std::sync::atomic::Ordering::Relaxed);
                                            let label =
                                                if paused {
                                                crate::i18n::t("继续扫描", "Resume Scan")
                                            } else {
                                                crate::i18n::t("暂停扫描", "Pause Scan")
                                            };
                                            if ui.button(label).clicked() {
                                                self.device_scanner.toggle_pause();
                                            }
                                        } else if ui.button(crate::i18n::t("扫描图库", "Scan Library")).clicked() {
                                            self.request_full_scan();
                                        }
                                    },
                                );
                                if icons::pin_button(ui, ctx, self.always_on_top)
                                    .on_hover_tip(if self.always_on_top {
                                        crate::i18n::t("取消置顶 (P)", "Unpin (P)")
                                    } else {
                                        crate::i18n::t("窗口置顶 (P)", "Pin on Top (P)")
                                    })
                                    .clicked()
                                {
                                    self.toggle_always_on_top(ctx);
                                }
                            }
                            WindowKind::StandaloneViewer => {
                                // 独立看图窗口：仅「信息」与「编辑」两个图标
                                if icons::info_button(ui, self.show_info)
                                    .on_hover_tip(crate::i18n::t("图片信息 (I)", "Image Info (I)"))
                                    .clicked()
                                {
                                    self.show_info = !self.show_info;
                                    if self.show_info {
                                        self.info_just_opened = true;
                                    }
                                }
                                if icons::edit_button(ui, self.edit_session.is_some())
                                    .on_hover_tip(crate::i18n::t("编辑图片", "Edit Image"))
                                    .clicked()
                                {
                                    self.toggle_edit_mode(ctx);
                                }
                            }
                        }
                    });
                });

                let r = ui.max_rect();
                ui.painter().line_segment(
                    [
                        egui::pos2(r.left() - 14.0, r.bottom() + 9.0),
                        egui::pos2(r.right() + 14.0, r.bottom() + 9.0),
                    ],
                    Stroke::new(1.0_f32, theme::border_subtle()),
                );
            });
    }

    fn show_bottom_bar(&mut self, parent_ui: &mut egui::Ui) {
        let frame = egui::Frame::new()
            .fill(theme::bg_surface())
            .inner_margin(Margin::symmetric(14, 6));

        egui::TopBottomPanel::bottom("rupic_bottom_bar")
            .frame(frame)
            .show_inside(parent_ui, |ui| {
                ui.style_mut().interaction.selectable_labels = false;
                let full_rect = ui.available_rect_before_wrap();
                let bar_height = 22.0_f32;
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(full_rect.width(), bar_height),
                    Sense::hover(),
                );

                ui.painter().line_segment(
                    [
                        egui::pos2(rect.left() - 14.0, rect.top() - 6.0),
                        egui::pos2(rect.right() + 14.0, rect.top() - 6.0),
                    ],
                    Stroke::new(1.0_f32, theme::border_subtle()),
                );

                // 主界面未打开任何文件/目录时，底栏不显示任何操作提示
                if self.window_kind == WindowKind::Main
                    && self.current_dir.is_none()
                    && self.files.is_empty()
                {
                    return;
                }

                if self.window_kind == WindowKind::Main && !self.embedded_viewer {
                    if self.force_home {
                        return;
                    }
                    let mut left_end_x = rect.left();
                    ui.allocate_new_ui(
                        egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                            theme::keycap(ui, "↑");
                            theme::keycap(ui, "↓");
                            ui.label(
                                egui::RichText::new(crate::i18n::t("切换侧栏项", "Sidebar"))
                                    .size(11.0)
                                    .color(theme::text_muted()),
                            );
                            ui.add_space(4.0);
                            let (sep_rect, _) =
                                ui.allocate_exact_size(Vec2::new(1.0, 12.0), Sense::hover());
                            ui.painter().rect_filled(
                                sep_rect,
                                CornerRadius::ZERO,
                                theme::border_subtle(),
                            );
                            ui.add_space(4.0);
                            theme::keycap(ui, crate::i18n::t("双击", "Dbl-Click"));
                            ui.label(
                                egui::RichText::new(crate::i18n::t("看图", "View"))
                                    .size(11.0)
                                    .color(theme::text_muted()),
                            );
                            ui.add_space(6.0);
                            theme::keycap(ui, crate::i18n::t(crate::i18n::t("Ctrl+滚轮", "Ctrl+Wheel"), "Ctrl+Wheel"));
                            ui.label(
                                egui::RichText::new(crate::i18n::t("缩放网格", "Grid Size"))
                                    .size(11.0)
                                    .color(theme::text_muted()),
                            );
                            left_end_x = ui.min_rect().right();
                        },
                    );
                    let count = if self.library_tab == LibraryTab::Timeline {
                        self.timeline_records.len()
                    } else {
                        self.files.len()
                    };
                    let label = if self.selected_paths.len() > 1 {
                        format!("{} / {count}", self.selected_paths.len())
                    } else {
                        if crate::i18n::is_english() {
                        format!("{count} items")
                    } else {
                        format!("共 {count} 张")
                    }
                    };
                    let mut right_start_x = rect.right();
                    ui.allocate_new_ui(
                        egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::right_to_left(egui::Align::Center)),
                        |ui| {
                            ui.label(
                                egui::RichText::new(label)
                                    .size(11.5)
                                    .color(theme::text_muted()),
                            );
                            right_start_x = ui.min_rect().left();
                        },
                    );
                    // 中央显示当前选中的图片路径/名称（严格限制在左右提示区之间，超出省略，悬浮显示全文）
                    let sel_name = if self.library_tab == LibraryTab::Timeline {
                        self.selected_timeline_path
                            .as_ref()
                            .map(|p| p.display().to_string())
                    } else {
                        self.files
                            .get(self.current_index)
                            .map(|p| p.display().to_string())
                    };
                    if let Some(name) = sel_name {
                        let safe_left = left_end_x + 16.0;
                        let safe_right = right_start_x - 16.0;
                        if safe_right - safe_left >= 60.0 {
                            let center_rect = egui::Rect::from_min_max(
                                egui::pos2(safe_left, rect.top()),
                                egui::pos2(safe_right, rect.bottom()),
                            );
                            ui.allocate_new_ui(
                                egui::UiBuilder::new()
                                    .max_rect(center_rect)
                                    .layout(egui::Layout::centered_and_justified(
                                        egui::Direction::LeftToRight,
                                    )),
                                |ui| {
                                    ui.set_clip_rect(center_rect);
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&name)
                                                .size(11.0)
                                                .color(theme::text_muted()),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    )
                                    .on_hover_tip(&name);
                                },
                            );
                        }
                    }
                    return;
                }

                // 左组：滚轮缩放图片 + T 缩略图 + （独立看图窗口时）B 无边框
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                        theme::keycap(
                            ui,
                            if self.wheel_switch_image {
                                crate::i18n::t("Ctrl+滚轮", "Ctrl+Wheel")
                            } else {
                                crate::i18n::t("滚轮", "Wheel")
                            },
                        );
                        ui.label(
                            egui::RichText::new(crate::i18n::t("缩放图片", "Zoom"))
                                .size(11.0)
                                .color(theme::text_muted()),
                        );

                        if self.window_kind == WindowKind::StandaloneViewer {
                            ui.add_space(10.0);
                            let borderless_resp = ui
                                .horizontal(|ui| {
                                    theme::keycap(ui, "B");
                                    ui.label(
                                        egui::RichText::new(crate::i18n::t("无边框", "Borderless"))
                                            .size(11.0)
                                            .color(if self.borderless {
                                                theme::accent()
                                            } else {
                                                theme::text_muted()
                                            }),
                                    );
                                })
                                .response
                                .interact(Sense::click());
                            if borderless_resp.clicked() {
                                self.toggle_borderless();
                            }
                        }

                        ui.add_space(10.0);
                        let thumb_resp = ui
                            .horizontal(|ui| {
                                theme::keycap(ui, "T");
                                ui.label(
                                    egui::RichText::new(crate::i18n::t("缩略图", "Filmstrip"))
                                        .size(11.0)
                                        .color(if self.show_filmstrip {
                                            theme::accent()
                                        } else {
                                            theme::text_muted()
                                        }),
                                );
                            })
                            .response
                            .interact(Sense::click());
                        if thumb_resp.clicked() {
                            self.show_filmstrip = !self.show_filmstrip;
                        }
                    },
                );

                // 中组：完美对称居中「上一张 [←] [→] 下一张」
                let cx = rect.center().x;
                let left_half = egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2((cx - 3.0).max(rect.left()), rect.bottom()),
                );
                let right_half = egui::Rect::from_min_max(
                    egui::pos2((cx + 3.0).min(rect.right()), rect.top()),
                    rect.max,
                );
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(left_half)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                        theme::keycap(ui, "←");
                        if self.wheel_switch_image {
                            theme::keycap(ui, crate::i18n::t("滚轮↑", "Wheel↑"));
                        }
                        ui.label(
                            egui::RichText::new(crate::i18n::t("上一张", "Prev"))
                                .size(11.0)
                                .color(theme::text_muted()),
                        );
                    },
                );
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(right_half)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(5.0, 0.0);
                        theme::keycap(ui, "→");
                        if self.wheel_switch_image {
                            theme::keycap(ui, crate::i18n::t("滚轮↓", "Wheel↓"));
                        }
                        ui.label(
                            egui::RichText::new(crate::i18n::t("下一张", "Next"))
                                .size(11.0)
                                .color(theme::text_muted()),
                        );
                    },
                );

                // 右组：分页与多页 TIFF
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);
                        if !self.files.is_empty() {
                            if ui.small_button("›").on_hover_tip(crate::i18n::t("下一张 (→)", "Next (→)")).clicked() {
                                self.step_image(1);
                            }
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} / {}",
                                    self.current_index + 1,
                                    self.files.len()
                                ))
                                .size(11.5)
                                .color(theme::text_muted()),
                            );
                            if ui.small_button("‹").on_hover_tip(crate::i18n::t("上一张 (←)", "Prev (←)")).clicked() {
                                self.step_image(-1);
                            }
                        }

                        let tiff_pages = self
                            .files
                            .get(self.current_index)
                            .and_then(|p| self.cache.get_full(p, self.current_page))
                            .map(|d| d.page_count)
                            .unwrap_or(1);
                        if tiff_pages > 1 {
                            ui.separator();
                            if ui.small_button("]").clicked()
                                && self.current_page + 1 < tiff_pages
                            {
                                self.current_page += 1;
                                if let Some(p) = self.files.get(self.current_index) {
                                    self.cache.request_full_with_priority(
                                        p,
                                        self.current_page,
                                        true,
                                    );
                                }
                            }
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} {}/{}", crate::i18n::t("页", "Page"),
                                    self.current_page + 1,
                                    tiff_pages
                                ))
                                .size(11.0)
                                .color(theme::accent()),
                            );
                            if ui.small_button("[").clicked() && self.current_page > 0 {
                                self.current_page -= 1;
                                if let Some(p) = self.files.get(self.current_index) {
                                    self.cache.request_full_with_priority(
                                        p,
                                        self.current_page,
                                        true,
                                    );
                                }
                            }
                        }
                    },
                );
            });
    }

    fn show_borderless_hover_controls(&mut self, ctx: &egui::Context) {
        let rect = ctx.screen_rect();
        let show = ctx.input(|i| {
            i.pointer.hover_pos().is_some_and(|p| {
                p.y - rect.top() < 56.0 && rect.right() - p.x < 180.0
            })
        });
        if !show {
            return;
        }
        egui::Area::new(egui::Id::new("borderless_hover_controls"))
            .fixed_pos(egui::pos2(rect.right() - 12.0, rect.top() + 12.0))
            .pivot(egui::Align2::RIGHT_TOP)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::bg_surface_translucent())
                    .corner_radius(CornerRadius::same(14))
                    .stroke(Stroke::new(
                        1.0_f32,
                        Color32::from_rgba_unmultiplied(90, 90, 108, 120),
                    ))
                    .inner_margin(Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.small_button(crate::i18n::t("有边框 (B)", "Bordered (B)")).clicked() {
                                self.toggle_borderless();
                            }
                            if ui.small_button("×").on_hover_tip(crate::i18n::t("关闭 (Esc)", "Close (Esc)")).clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                        });
                    });
            });
    }
}

impl eframe::App for RuPicApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.centered_once {
            self.centered_once = true;
            if let (Some(mon), Some(outer)) = (
                ctx.input(|i| i.viewport().monitor_size),
                ctx.input(|i| i.viewport().outer_rect),
            ) {
                let sz = outer.size();
                let pos = egui::pos2(((mon.x - sz.x) * 0.5).max(0.0), ((mon.y - sz.y) * 0.5).max(0.0));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
            }
        }
        if self.cache.poll_ready() || self.dir_tree.poll_ready() || self.ai_manager.poll_events() {
            ctx.request_repaint();
        }
        if self.ai_window_open {
            let parent_outer = ctx.input(|i| i.viewport().outer_rect);
            let active_for_ai = if self.library_tab == LibraryTab::Timeline && !self.embedded_viewer {
                self.selected_timeline_path
                    .clone()
                    .or_else(|| self.files.get(self.current_index).cloned())
            } else {
                self.files
                    .get(self.current_index)
                    .cloned()
                    .or_else(|| self.selected_timeline_path.clone())
            };
            let ai_act = ai_window::show_ai_window(
                ctx,
                parent_outer,
                &mut self.ai_window_open,
                &mut self.ai_dock_right,
                active_for_ai.as_ref(),
                &mut self.ai_manager,
                &mut self.ai_profile,
            );
            if let Some(p) = ai_act.select_path {
                if let Some(idx) = self.files.iter().position(|x| x == &p) {
                    self.go_to(idx);
                }
            }
            if self.ai_manager.is_busy() {
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
        }
        while let Ok(evt) = self.cloud_done_rx.try_recv() {
            match evt {
                CloudEvent::FileProgress(p, prog) => {
                    self.downloading_files.insert(p, prog);
                }
                CloudEvent::FileDone(done_path) => {
                    self.downloading_files.remove(&done_path);
                    self.cache.invalidate_path(&done_path);
                    self.thumb_textures.remove(&done_path);
                    self.full_textures.retain(|k, _| k.path != done_path);
                    self.cache.request_thumb(&done_path);
                    if self.files.get(self.current_index) == Some(&done_path) {
                        self.cache.request_full_with_priority(&done_path, 0, true);
                    }
                }
                CloudEvent::DirDone(dir) => {
                    self.downloading_dirs.remove(&dir);
                    self.dir_tree.reprobe_dir(&dir);
                }
            }
            ctx.request_repaint();
        }

        if !self.fullscreen && !ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
            if let Some(inner) = ctx.input(|i| i.viewport().inner_rect) {
                if inner.width() >= 420.0 && inner.height() >= 320.0 {
                    self.last_normal_size = Some(inner.size());
                }
            }
        }

        self.handle_window_resize(ctx);
        self.handle_shortcuts(ctx);
        self.handle_dropped_files(ctx);

        let active_tex = if self.is_viewing_image() {
            self.ensure_active_texture(ctx)
        } else {
            None
        };
        let active_path = self.files.get(self.current_index).cloned();
        if active_tex.is_some() {
            self.preupload_neighbor_texture(ctx);
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::bg_canvas()))
            .show(ctx, |root_ui| {
                let hide_chrome = self.window_kind == WindowKind::StandaloneViewer && self.borderless;
                if !hide_chrome {
                    self.show_header_bar(root_ui, ctx);
                    self.show_bottom_bar(root_ui);
                }

                // 主界面窗口：支持「文件夹」与「时间线」双组织形式 + 内嵌看图（支持缩略图底栏）
                if self.last_ipc_poll.elapsed().as_millis() >= 250 {
            self.last_ipc_poll = std::time::Instant::now();
            let is_viewer = self.window_kind == WindowKind::StandaloneViewer;
            if let Some(payload) = crate::win_shell::poll_ipc_payload(is_viewer) {
                if let Some(path_str) = payload.strip_prefix("file:") {
                    self.open_file(PathBuf::from(path_str));
                } else if let Some(rest) = payload.strip_prefix("dir:") {
                    if let Some((rec_flag, dir_str)) = rest.split_once(':') {
                        self.force_home = false;
                        self.library_tab = LibraryTab::Folders;
                        self.open_dir_with_cap(
                            PathBuf::from(dir_str),
                            rec_flag == "1" || self.recursive_default,
                            true,
                        );
                    }
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }

        if self.window_kind == WindowKind::Main {
                    // 主界面（欢迎界面）：首次打开无图库，或用户点击「回到 RuPic 主界面」
                    if self.force_home
                        || (!self.has_scanned_once
                            && self.timeline_records.is_empty()
                            && self.current_dir.is_none()
                            && self.files.is_empty()
                            && !self.device_scanner.is_running.load(std::sync::atomic::Ordering::Relaxed))
                    {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::new().fill(theme::bg_canvas()))
                            .show_inside(root_ui, |ui| {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(ui.available_height() * 0.24);
                                    let (logo_rect, _) = ui.allocate_exact_size(
                                        Vec2::new(52.0, 52.0),
                                        Sense::hover(),
                                    );
                                    icons::paint_rupic_logo(ui.painter(), logo_rect);
                                    ui.add_space(10.0);
                                    ui.heading(
                                        egui::RichText::new("RuPic")
                                            .size(34.0)
                                            .strong()
                                            .color(theme::text_primary()),
                                    );
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(crate::i18n::t("极速、低占用的 Rust 原生看图软件", "Fast, lightweight native Rust image viewer"))
                                            .size(13.0)
                                            .color(theme::text_muted()),
                                    );
                                    ui.add_space(22.0);
                                    ui.horizontal(|ui| {
                                        let btn_w = 232.0_f32;
                                        ui.add_space((ui.available_width() - btn_w).max(0.0) * 0.5);
                                        if theme::pill_button(ui, crate::i18n::t("  打开图库  ", "  Open Library  "), true).clicked()
                                        {
                                            self.force_home = false;
                                            if self.timeline_records.is_empty() && !self.has_scanned_once {
                                                self.request_full_scan();
                                            } else {
                                                if let Ok(db) = LibraryDb::open() {
                                                    self.timeline_records = db.query_timeline(1_000_000);
                                                }
                                                self.library_tab = LibraryTab::Timeline;
                                            }
                                        }
                                        ui.add_space(12.0);
                                        let open_resp =
                                            theme::pill_button(ui, crate::i18n::t("  打开文件/文件夹  ", "  Open File / Folder  "), false);
                                        let open_popup =
                                            ui.make_persistent_id("rupic_home_open_popup");
                                        if open_resp.clicked() {
                                            ui.memory_mut(|m| m.toggle_popup(open_popup));
                                        }
                                        egui::popup_below_widget(
                                            ui,
                                            open_popup,
                                            &open_resp,
                                            egui::PopupCloseBehavior::CloseOnClick,
                                            |ui| {
                                                ui.set_min_width(148.0);
                                                if ui.button(crate::i18n::t("打开图片文件...", "Open Image File...")).clicked() {
                                                    self.pick_file_dialog();
                                                }
                                                if ui.button(crate::i18n::t("打开文件夹...", "Open Folder...")).clicked() {
                                                    self.force_home = false;
                                                    self.library_tab = LibraryTab::Folders;
                                                    self.pick_folder_dialog();
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(14.0);
                                    ui.label(
                                        egui::RichText::new(
                                            crate::i18n::t(
                                                "拖放图片或文件夹即可开始浏览",
                                                "Drop images or folders here to start browsing",
                                            ),
                                        )
                                        .size(11.5)
                                        .color(theme::text_muted()),
                                    );

                                    if !self.recent_paths.is_empty() {
                                        ui.add_space(24.0);
                                        let list_w = (ui.available_width() - 80.0).clamp(240.0, 440.0);
                                        let mut clicked_path: Option<PathBuf> = None;
                                        let mut clear_all = false;
                                        ui.allocate_ui(Vec2::new(list_w, 0.0), |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(crate::i18n::t("最近打开", "Recent"))
                                                        .size(11.0)
                                                        .color(theme::text_muted()),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        let clr = ui
                                                            .add(
                                                                egui::Label::new(
                                                                    egui::RichText::new(crate::i18n::t("清除历史", "Clear History"))
                                                                        .size(11.0)
                                                                        .color(theme::text_muted()),
                                                                )
                                                                .selectable(false)
                                                                .sense(Sense::click()),
                                                            )
                                                            .on_hover_tip(crate::i18n::t("清空打开历史记录", "Clear recent history"));
                                                        if clr.hovered() {
                                                            ctx.set_cursor_icon(
                                                                CursorIcon::PointingHand,
                                                            );
                                                        }
                                                        if clr.clicked() {
                                                            clear_all = true;
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add_space(4.0);
                                            for p in self.recent_paths.iter().take(6) {
                                                let tag = if p.is_dir() {
                                                    crate::i18n::t("文件夹", "Folder")
                                                } else {
                                                    crate::i18n::t("文件", "File")
                                                };
                                                let disp = format!("[{tag}] {}", p.display());
                                                let row = ui
                                                    .add_sized(
                                                        [list_w, 22.0],
                                                        egui::Label::new(
                                                            egui::RichText::new(disp)
                                                                .size(11.5)
                                                                .color(theme::text_muted()),
                                                        )
                                                        .truncate()
                                                        .selectable(false)
                                                        .sense(Sense::click()),
                                                    )
                                                    .on_hover_tip(p.display().to_string());
                                                if row.hovered() {
                                                    ui.painter().rect_filled(
                                                        row.rect.expand2(Vec2::new(6.0, 1.0)),
                                                        CornerRadius::same(5),
                                                        theme::bg_pill_hover(),
                                                    );
                                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                                }
                                                if row.clicked() {
                                                    clicked_path = Some(p.clone());
                                                }
                                            }
                                        });
                                        if clear_all {
                                            self.recent_paths.clear();
                                            self.save_config();
                                        } else if let Some(p) = clicked_path {
                                            if p.is_dir() {
                                                self.force_home = false;
                                                self.library_tab = LibraryTab::Folders;
                                                self.open_dir_with_cap(
                                                    p,
                                                    self.recursive_default,
                                                    false,
                                                );
                                            } else if p.is_file() {
                                                self.record_recent(&p);
                                                spawn_new_viewer_window(&p);
                                            } else {
                                                self.recent_paths.retain(|x| x != &p);
                                                self.save_config();
                                            }
                                        }
                                    }
                                });
                            });
                        return;
                    }

                    if self.library_tab == LibraryTab::Timeline {
                        let embedded_flag = self.embedded_viewer;
                        let show_filmstrip = self.show_filmstrip;
                        let filmstrip_dock = self.filmstrip_dock;
                        let active_tex_clone = active_tex.clone();
                        let active_path_clone = active_path.clone();
                        let mut viewer_state = std::mem::take(&mut self.viewer);
                        let files_len = self.files.len();
                        let current_index = self.current_index;
                        let mut filmstrip_select: Option<usize> = None;
                        let mut filmstrip_settings = false;
                        let scroll_to_active = self.scroll_filmstrip_to_active;
                        let mut embedded_canvas_action = viewer::CanvasAction::default();
                        let show_info = self.show_info;
                        let edit_active = self.edit_session.is_some();
                        let wheel_switch = self.wheel_switch_image;
                        let mut edit_session_opt = self.edit_session.take();
                        let mut exit_edit = false;
                        let mut saved_overwrite_path: Option<PathBuf> = None;

                        let tl_filtered: Vec<PhotoRecord> =
                            if self.search_query.is_empty() && !self.favorites_only {
                                self.timeline_records.clone()
                            } else {
                                let q = self.search_query.to_lowercase();
                                self.timeline_records
                                    .iter()
                                    .filter(|r| {
                                        (!self.favorites_only || self.favorites.contains(&r.path))
                                            && (q.is_empty() || self.matches_search(&r.path, &q))
                                    })
                                    .cloned()
                                    .collect()
                            };
                        if let Some((ref k, _)) = active_tex_clone {
                            self.update_detail_tile(ctx, k);
                        }
                        let detail_overlay_opt = active_tex_clone.as_ref().and_then(|(ak, _)| {
                            self.detail_tile
                                .as_ref()
                                .filter(|(dk, _, _)| dk == ak)
                                .map(|(_, h, r)| (h.clone(), *r))
                        });
                        let prev_time_selected = self.time_tree.selected;
                        let tl_search_reasons: HashMap<PathBuf, String> =
                            if self.search_query.is_empty() {
                                HashMap::new()
                            } else {
                                let q = self.search_query.to_lowercase();
                                tl_filtered
                                    .iter()
                                    .filter_map(|r| {
                                        self.search_match_reason(&r.path, &q)
                                            .map(|reason| (r.path.clone(), reason))
                                    })
                                    .collect()
                            };
                        let tl_act = timeline::show_timeline(
                            root_ui,
                            ctx,
                            &tl_filtered,
                            &self.selected_paths,
                            &self.favorites,
                            &mut self.favorites_only,
                            &self.downloading_files,
                            &mut self.search_query,
                            &mut self.search_scope,
                            &mut self.focus_search,
                            &tl_search_reasons,
                            &self.ai_profile.enabled_providers(),
                            &mut self.time_tree,
                            &self.device_scanner,
                            self.has_scanned_once,
                            &mut self.gallery_layout,
                            &mut self.thumb_size,
                            &mut self.show_dir_tree,
                            show_info,
                            edit_active,
                            embedded_flag,
                            &mut self.cache,
                            &mut self.thumb_textures,
                            |ui, cache, thumb_textures| {
                                if show_filmstrip && !self.files.is_empty() {
                                    let fact = filmstrip::show_filmstrip(
                                        ui,
                                        ctx,
                                        filmstrip_dock,
                                        &self.files,
                                        current_index,
                                        scroll_to_active,
                                        cache,
                                        thumb_textures,
                                    );
                                    filmstrip_select = fact.select_index;
                                    filmstrip_settings = fact.open_settings;
                                }
                                egui::CentralPanel::default()
                                    .frame(egui::Frame::new().fill(theme::bg_canvas()))
                                    .show_inside(ui, |ui| {
                                        if let Some(ref mut es) = edit_session_opt {
                                            if let Some(ref tex) = es.texture.clone() {
                                                let disable_pan = es.tool != editor::EditTool::None;
                                                embedded_canvas_action = viewer::render_image_canvas(
                                                    ui,
                                                    ctx,
                                                    tex,
                                                    &mut viewer_state,
                                                    false,
                                                    false,
                                                    false,
                                                    self.show_checkerboard,
                                                    wheel_switch,
                                                    disable_pan,
                                                    &self.ai_profile.enabled_providers(),
                                                    None,
                                                    false,
                                                );
                                                let (ea, blocked) = editor::show_edit_floating_bars(
                                                    ctx,
                                                    ui.max_rect(),
                                                    viewer_state.last_image_rect,
                                                    es,
                                                );
                                                if ea.exit {
                                                    exit_edit = true;
                                                }
                                                if ea.saved_overwrite {
                                                    saved_overwrite_path = Some(es.path.clone());
                                                }
                                                editor::handle_and_paint_canvas_overlay(
                                                    ui,
                                                    ctx,
                                                    viewer_state.last_image_rect,
                                                    &blocked,
                                                    es,
                                                );
                                            }
                                        } else if let Some((_, ref tex)) = active_tex_clone {
                                            embedded_canvas_action = viewer::render_image_canvas(
                                                ui,
                                                ctx,
                                                tex,
                                                &mut viewer_state,
                                                false,
                                                false,
                                                true,
                                                self.show_checkerboard,
                                                wheel_switch,
                                                false,
                                                &self.ai_profile.enabled_providers(),
                                                detail_overlay_opt.as_ref().map(|(h, r)| (h, *r)),
                                                active_path_clone
                                                    .as_ref()
                                                    .is_some_and(|p| self.favorites.contains(p)),
                                            );
                                        } else if let Some(ref p) = active_path_clone {
                                            if let Some(thumb) = thumb_textures.get(p) {
                                                embedded_canvas_action = viewer::render_image_canvas(
                                                    ui,
                                                    ctx,
                                                    thumb,
                                                    &mut viewer_state,
                                                    false,
                                                    true,
                                                    true,
                                                    self.show_checkerboard,
                                                    wheel_switch,
                                                    false,
                                                    &self.ai_profile.enabled_providers(),
                                                    None,
                                                    self.favorites.contains(p),
                                                );
                                            } else if files_len > 0 {
                                                ui.centered_and_justified(|ui| {
                                                    ui.spinner();
                                                });
                                            }
                                        }
                                    });
                            },
                        );
                        self.edit_session = if exit_edit { None } else { edit_session_opt };
                        if let Some(p) = saved_overwrite_path {
                            self.full_textures.retain(|k, _| k.path != p);
                            self.thumb_textures.remove(&p);
                            self.cache.request_full_with_priority(&p, 0, true);
                        }
                        self.viewer = viewer_state;
                        self.handle_canvas_action(ctx, embedded_canvas_action, active_path.as_ref());
                        self.scroll_filmstrip_to_active = false;
                        if tl_act.toggle_edit {
                            self.toggle_edit_mode(ctx);
                        }
                        if let Some(idx) = filmstrip_select {
                            self.go_to(idx);
                        }
                        if filmstrip_settings {
                            self.show_settings = true;
                        }
                        if embedded_flag && active_tex.is_none() && !self.files.is_empty() {
                            self.cache.prefetch_window(
                                &self.files,
                                self.current_index,
                                self.current_page,
                            );
                        }
                        if tl_act.config_changed {
                            self.save_config();
                        }
                        if tl_act.start_scan {
                            self.request_full_scan();
                        }
                        if tl_act.toggle_pause {
                            self.device_scanner.toggle_pause();
                        }
                        if tl_act.refresh_db {
                            if let Ok(db) = LibraryDb::open() {
                                self.timeline_records = db.query_timeline(1_000_000);
                            }
                        }
                        if tl_act.switch_to_folders {
                            self.ensure_folder_loaded();
                            self.library_tab = LibraryTab::Folders;
                            self.embedded_viewer = false;
                            self.last_view = LastView::Folders;
                            self.save_config();
                        }
                        if tl_act.exit_embedded {
                            self.embedded_viewer = false;
                        }
                        if self.embedded_viewer
                            && tl_act.open_path.is_none()
                            && self.time_tree.selected != prev_time_selected
                        {
                            self.sync_timeline_embedded_viewer();
                        }
                        if tl_act.toggle_info {
                            self.show_info = !self.show_info;
                            if self.show_info {
                                self.info_just_opened = true;
                            }
                        }
                        if let Some(path) = tl_act.select_path {
                            self.selected_timeline_path = Some(path);
                        }
                        if let Some((clicked, ctrl, shift)) = tl_act.select_click {
                            let ordered: Vec<PathBuf> = tl_filtered
                                .iter()
                                .filter(|r| self.time_tree.matches(r.taken_ts))
                                .map(|r| r.path.clone())
                                .collect();
                            self.apply_gallery_selection(&ordered, clicked, ctrl, shift);
                        }
                        if let Some(path) = tl_act.download_cloud {
                            self.spawn_cloud_download(&path);
                        }
                        if let Some((path, prov_idx)) = tl_act.ai_vision_single {
                            self.ai_profile.active_provider_idx = prov_idx;
                            self.ai_profile.save();
                            self.selected_timeline_path = Some(path.clone());
                            self.open_ai_vision(vec![path], false);
                        }
                        if let Some((batch, prov_idx)) = tl_act.ai_vision_batch {
                            self.ai_profile.active_provider_idx = prov_idx;
                            self.ai_profile.save();
                            self.open_ai_vision(batch, true);
                        }
                        if let Some(path) = tl_act.show_properties {
                            self.properties_path = Some(path);
                            self.show_info = true;
                            self.info_just_opened = true;
                        }
                        if let Some(path) = tl_act.toggle_favorite {
                            self.toggle_favorite(&path);
                        }
                        if tl_act.move_selected {
                            let targets: Vec<PathBuf> = self.selected_paths.drain().collect();
                            self.selection_anchor = None;
                            self.move_images_to_folder(targets);
                        }
                        if let Some(path) = tl_act.move_path {
                            self.move_images_to_folder(vec![path]);
                        }
                        if let Some(paths) = tl_act.drag_out_paths {
                            let _ = crate::win_shell::start_file_drag(&paths);
                        }
                        if tl_act.delete_selected {
                            self.delete_selected_images();
                        }
                        if let Some(path) = tl_act.open_new_window {
                            spawn_new_viewer_window(&path);
                        }
                        if let Some(path) = tl_act.copy_image {
                            self.copy_image_file_to_clipboard(&path);
                        }
                        if let Some(path) = tl_act.reveal_in_explorer {
                            crate::win_shell::reveal_in_explorer(&path);
                        }
                        if let Some(path) = tl_act.delete_path {
                            self.delete_image(&path);
                        }
                        if let Some(path) = tl_act.set_wallpaper {
                            let _ = crate::win_shell::set_as_wallpaper(&path);
                        }
                        if let Some(path) = tl_act.open_path {
                            // 保持在时间线视图中打开大图，左侧保留时间线侧栏
                            let list: Vec<PathBuf> = self
                                .timeline_records
                                .iter()
                                .filter(|r| self.time_tree.matches(r.taken_ts))
                                .map(|r| r.path.clone())
                                .collect();
                            let idx = list.iter().position(|p| p == &path).unwrap_or(0);
                            self.files = if list.is_empty() { vec![path] } else { list };
                            self.current_index = idx;
                            self.current_page = 0;
                            self.embedded_viewer = true;
                            self.viewer.reset_view();
                            self.scroll_filmstrip_to_active = true;
                            self.cache.prefetch_window(&self.files, self.current_index, 0);
                        }
                        return;
                    }

                    let embedded_flag = self.embedded_viewer;
                    let show_filmstrip = self.show_filmstrip;
                    let filmstrip_dock = self.filmstrip_dock;
                    let active_tex_clone = active_tex.clone();
                    let active_path_clone = active_path.clone();
                    let mut viewer_state = std::mem::take(&mut self.viewer);
                    let files_len = self.files.len();
                    let current_index = self.current_index;
                    let mut filmstrip_select: Option<usize> = None;
                    let mut filmstrip_settings = false;
                    let scroll_to_active = self.scroll_filmstrip_to_active;

                    let mut embedded_canvas_action = viewer::CanvasAction::default();
                    let show_info = self.show_info;
                    let edit_active = self.edit_session.is_some();
                    let wheel_switch = self.wheel_switch_image;
                    let mut edit_session_opt = self.edit_session.take();
                    let mut exit_edit = false;
                    let mut saved_overwrite_path: Option<PathBuf> = None;

                    if self.search_query.is_empty() && self.files_from_search {
                        if let Some(ref d) = self.current_dir.clone() {
                            self.files = scanner::scan_directory(d, self.recursive_active);
                            scanner::sort_files(&mut self.files, self.sort_by);
                            self.current_index = self.current_index.min(self.files.len().saturating_sub(1));
                        }
                        self.files_from_search = false;
                    }
                    let br_filtered: Vec<PathBuf> =
                        if self.search_query.is_empty() && !self.favorites_only {
                            self.files.clone()
                        } else if self.search_scope == SearchScope::WholeLibrary {
                            if self.timeline_records.is_empty() {
                                if let Ok(db) = LibraryDb::open() {
                                    self.timeline_records = db.query_timeline(1_000_000);
                                }
                            }
                            let q = self.search_query.to_lowercase();
                            self.timeline_records
                                .iter()
                                .filter(|r| {
                                    (!self.favorites_only || self.favorites.contains(&r.path))
                                        && (q.is_empty() || self.matches_search(&r.path, &q))
                                })
                                .map(|r| r.path.clone())
                                .collect()
                        } else {
                            let q = self.search_query.to_lowercase();
                            self.files
                                .iter()
                                .filter(|p| {
                                    (!self.favorites_only || self.favorites.contains(*p))
                                        && (q.is_empty() || self.matches_search(p, &q))
                                })
                                .cloned()
                                .collect()
                        };
                    if let Some((ref k, _)) = active_tex_clone {
                        self.update_detail_tile(ctx, k);
                    }
                    let detail_overlay_opt = active_tex_clone.as_ref().and_then(|(ak, _)| {
                        self.detail_tile
                            .as_ref()
                            .filter(|(dk, _, _)| dk == ak)
                            .map(|(_, h, r)| (h.clone(), *r))
                    });
                    let br_search_reasons: HashMap<PathBuf, String> =
                        if self.search_query.is_empty() {
                            HashMap::new()
                        } else {
                            let q = self.search_query.to_lowercase();
                            br_filtered
                                .iter()
                                .filter_map(|p| {
                                    self.search_match_reason(p, &q)
                                        .map(|reason| (p.clone(), reason))
                                })
                                .collect()
                        };
                    let act = browser::show_browser(
                        root_ui,
                        ctx,
                        self.current_dir.as_ref(),
                        &mut self.dir_tree,
                        &br_filtered,
                        current_index,
                        &self.selected_paths,
                        &self.favorites,
                        &mut self.favorites_only,
                        &self.downloading_files,
                        &self.downloading_dirs,
                        &mut self.search_query,
                        &mut self.search_scope,
                        &mut self.focus_search,
                        &br_search_reasons,
                        &self.ai_profile.enabled_providers(),
                        &mut self.gallery_layout,
                        &mut self.sort_by,
                        &mut self.thumb_size,
                        &mut self.show_dir_tree,
                        show_info,
                        edit_active,
                        embedded_flag,
                        &mut self.cache,
                        &mut self.thumb_textures,
                        |ui, cache, thumb_textures| {
                            if show_filmstrip && !self.files.is_empty() {
                                let fact = filmstrip::show_filmstrip(
                                    ui,
                                    ctx,
                                    filmstrip_dock,
                                    &self.files,
                                    current_index,
                                    scroll_to_active,
                                    cache,
                                    thumb_textures,
                                );
                                filmstrip_select = fact.select_index;
                                filmstrip_settings = fact.open_settings;
                            }
                            egui::CentralPanel::default()
                                .frame(egui::Frame::new().fill(theme::bg_canvas()))
                                .show_inside(ui, |ui| {
                                    if let Some(ref mut es) = edit_session_opt {
                                        if let Some(ref tex) = es.texture.clone() {
                                            let disable_pan = es.tool != editor::EditTool::None;
                                            embedded_canvas_action = viewer::render_image_canvas(
                                                ui,
                                                ctx,
                                                tex,
                                                &mut viewer_state,
                                                false,
                                                false,
                                                false,
                                                self.show_checkerboard,
                                                wheel_switch,
                                                disable_pan,
                                                &self.ai_profile.enabled_providers(),
                                                None,
                                                false,
                                            );
                                            let (ea, blocked) = editor::show_edit_floating_bars(
                                                ctx,
                                                ui.max_rect(),
                                                viewer_state.last_image_rect,
                                                es,
                                            );
                                            if ea.exit {
                                                exit_edit = true;
                                            }
                                            if ea.saved_overwrite {
                                                saved_overwrite_path = Some(es.path.clone());
                                            }
                                            editor::handle_and_paint_canvas_overlay(
                                                ui,
                                                ctx,
                                                viewer_state.last_image_rect,
                                                &blocked,
                                                es,
                                            );
                                        }
                                    } else if let Some((_, ref tex)) = active_tex_clone {
                                        embedded_canvas_action = viewer::render_image_canvas(
                                            ui,
                                            ctx,
                                            tex,
                                            &mut viewer_state,
                                            false,
                                            false,
                                            true,
                                            self.show_checkerboard,
                                            wheel_switch,
                                            false,
                                            &self.ai_profile.enabled_providers(),
                                            detail_overlay_opt.as_ref().map(|(h, r)| (h, *r)),
                                            active_path_clone
                                                .as_ref()
                                                .is_some_and(|p| self.favorites.contains(p)),
                                        );
                                    } else if let Some(ref p) = active_path_clone {
                                        if let Some(thumb) = thumb_textures.get(p) {
                                            embedded_canvas_action = viewer::render_image_canvas(
                                                ui,
                                                ctx,
                                                thumb,
                                                &mut viewer_state,
                                                false,
                                                true,
                                                true,
                                                self.show_checkerboard,
                                                wheel_switch,
                                                false,
                                                &self.ai_profile.enabled_providers(),
                                                None,
                                                self.favorites.contains(p),
                                            );
                                        } else if files_len > 0 {
                                            ui.centered_and_justified(|ui| {
                                                ui.spinner();
                                            });
                                        }
                                    }
                                });
                        },
                    );
                    self.edit_session = if exit_edit { None } else { edit_session_opt };
                    if let Some(p) = saved_overwrite_path {
                        self.full_textures.retain(|k, _| k.path != p);
                        self.thumb_textures.remove(&p);
                        self.cache.request_full_with_priority(&p, 0, true);
                    }
                    self.viewer = viewer_state;
                    self.handle_canvas_action(ctx, embedded_canvas_action, active_path.as_ref());
                    self.scroll_filmstrip_to_active = false;
                    if act.toggle_edit {
                        self.toggle_edit_mode(ctx);
                    }
                    if let Some(idx) = filmstrip_select {
                        self.go_to(idx);
                    }
                    if filmstrip_settings {
                        self.show_settings = true;
                    }

                    if embedded_flag && active_tex.is_none() && !self.files.is_empty() {
                        self.cache
                            .prefetch_window(&self.files, self.current_index, self.current_page);
                    }
                    if act.config_changed {
                        self.save_config();
                    }
                    if act.sort_changed {
                        let selected = self.files.get(self.current_index).cloned();
                        scanner::sort_files(&mut self.files, self.sort_by);
                        if let Some(sel) = selected {
                            if let Some(pos) = self.files.iter().position(|p| p == &sel) {
                                self.current_index = pos;
                            }
                        }
                    }
                    if let Some(idx) = act.select_index {
                        if let Some(p) = br_filtered.get(idx) {
                            if let Some(orig) = self.files.iter().position(|x| x == p) {
                                self.current_index = orig;
                            }
                        }
                    }
                    if let Some((clicked, ctrl, shift)) = act.select_click {
                        self.apply_gallery_selection(&br_filtered, clicked, ctrl, shift);
                    }
                    if let Some(path) = act.download_cloud {
                        self.spawn_cloud_download(&path);
                    }
                    if let Some(dir) = act.download_cloud_dir {
                        self.spawn_cloud_dir_download(dir);
                    }
                    if let Some((path, prov_idx)) = act.ai_vision_single {
                        self.ai_profile.active_provider_idx = prov_idx;
                        self.ai_profile.save();
                        if let Some(orig) = self.files.iter().position(|x| x == &path) {
                            self.current_index = orig;
                        }
                        self.open_ai_vision(vec![path], false);
                    }
                    if let Some((batch, prov_idx)) = act.ai_vision_batch {
                        self.ai_profile.active_provider_idx = prov_idx;
                        self.ai_profile.save();
                        self.open_ai_vision(batch, true);
                    }
                    if let Some((dir, prov_idx)) = act.ai_vision_dir {
                        self.ai_profile.active_provider_idx = prov_idx;
                        self.ai_profile.save();
                        let dir_files = scanner::scan_directory(&dir, false);
                        self.open_ai_vision(dir_files, true);
                    }
                    if let Some(path) = act.show_properties {
                        self.properties_path = Some(path);
                        self.show_info = true;
                        self.info_just_opened = true;
                    }
                    if let Some(path) = act.toggle_favorite {
                        self.toggle_favorite(&path);
                    }
                    if act.move_selected {
                        let targets: Vec<PathBuf> = self.selected_paths.drain().collect();
                        self.selection_anchor = None;
                        self.move_images_to_folder(targets);
                    }
                    if let Some(path) = act.move_path {
                        self.move_images_to_folder(vec![path]);
                    }
                    if let Some(paths) = act.drag_out_paths {
                        let _ = crate::win_shell::start_file_drag(&paths);
                    }
                    if let Some(dir) = act.delete_dir {
                        self.confirm_delete_dir = Some(dir);
                    }
                    if act.delete_selected {
                        self.delete_selected_images();
                    }
                    if let Some(idx) = act.open_index {
                        if let Some(target_path) = br_filtered.get(idx).cloned() {
                            if let Some(orig) = self.files.iter().position(|x| x == &target_path) {
                                self.go_to(orig);
                            } else {
                                self.files = br_filtered.clone();
                                self.files_from_search = true;
                                self.go_to(idx);
                            }
                            self.embedded_viewer = true;
                            self.viewer.reset_view();
                            self.cache
                                .prefetch_window(&self.files, self.current_index, 0);
                        }
                    }
                    if let Some(path) = act.open_new_window {
                        spawn_new_viewer_window(&path);
                    }
                    if let Some(path) = act.copy_image {
                        self.copy_image_file_to_clipboard(&path);
                    }
                    if let Some(path) = act.reveal_in_explorer {
                        crate::win_shell::reveal_in_explorer(&path);
                    }
                    if let Some(path) = act.delete_path {
                        self.delete_image(&path);
                    }
                    if let Some(path) = act.set_wallpaper {
                        let _ = crate::win_shell::set_as_wallpaper(&path);
                    }
                    if let Some(dir) = act.select_dir {
                        self.select_dir_in_tree(dir);
                    }
                    if let Some(hdir) = act.hide_dir {
                        if !self.hidden_dirs.contains(&hdir) {
                            self.hidden_dirs.push(hdir.clone());
                            self.dir_tree.set_hidden_dirs(&self.hidden_dirs);
                            self.save_config();
                        }
                        if self.current_dir.as_ref().is_some_and(|c| c.starts_with(&hdir)) {
                            self.current_dir = None;
                            self.files.clear();
                            self.embedded_viewer = false;
                        }
                    }
                    if act.toggle_info {
                        self.show_info = !self.show_info;
                        if self.show_info {
                            self.info_just_opened = true;
                        }
                    }
                    if act.exit_embedded {
                        self.embedded_viewer = false;
                    }
                    if act.switch_to_timeline {
                        if let Ok(db) = LibraryDb::open() {
                            self.timeline_records = db.query_timeline(1_000_000);
                        }
                        self.library_tab = LibraryTab::Timeline;
                        self.embedded_viewer = false;
                        self.last_view = LastView::Timeline;
                        self.save_config();
                    }
                    if act.refresh_dir {
                        if let Some(dir) = self.current_dir.clone() {
                            self.select_dir_in_tree(dir);
                        }
                    }
                    if act.pick_folder {
                        self.pick_folder_dialog();
                    }
                    return;
                }

                // 独立看图窗口：支持四边可吸附缩略图栏与无边框模式
                if self.show_filmstrip && !self.files.is_empty() {
                    let act = filmstrip::show_filmstrip(
                        root_ui,
                        ctx,
                        self.filmstrip_dock,
                        &self.files,
                        self.current_index,
                        self.scroll_filmstrip_to_active,
                        &mut self.cache,
                        &mut self.thumb_textures,
                    );
                    self.scroll_filmstrip_to_active = false;
                    if let Some(idx) = act.select_index {
                        self.go_to(idx);
                    }
                    if let Some(p) = act.drag_out_path {
                        let _ = crate::win_shell::start_file_drag(&[p]);
                    }
                    if act.open_settings {
                        self.show_settings = true;
                    }
                }

                let mut edit_session_opt = self.edit_session.take();
                let mut exit_edit = false;
                let mut saved_overwrite_path: Option<PathBuf> = None;
                let wheel_switch = self.wheel_switch_image;
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().fill(theme::bg_canvas()))
                    .show_inside(root_ui, |ui| {
                        if let Some(ref mut es) = edit_session_opt {
                            if let Some(ref tex) = es.texture.clone() {
                                let disable_pan = es.tool != editor::EditTool::None;
                                let ca = viewer::render_image_canvas(
                                    ui,
                                    ctx,
                                    tex,
                                    &mut self.viewer,
                                    self.borderless,
                                    false,
                                    false,
                                    self.show_checkerboard,
                                    wheel_switch,
                                    disable_pan,
                                    &self.ai_profile.enabled_providers(),
                                    None,
                                    false,
                                );
                                let (ea, blocked) = editor::show_edit_floating_bars(
                                    ctx,
                                    ui.max_rect(),
                                    self.viewer.last_image_rect,
                                    es,
                                );
                                if ea.exit {
                                    exit_edit = true;
                                }
                                if ea.saved_overwrite {
                                    saved_overwrite_path = Some(es.path.clone());
                                }
                                editor::handle_and_paint_canvas_overlay(
                                    ui,
                                    ctx,
                                    self.viewer.last_image_rect,
                                    &blocked,
                                    es,
                                );
                                self.handle_canvas_action(ctx, ca, active_path.as_ref());
                            }
                        } else if let Some((ref ak, ref tex)) = active_tex {
                            let detail_overlay_opt = self
                                .detail_tile
                                .as_ref()
                                .filter(|(dk, _, _)| dk == ak)
                                .map(|(_, h, r)| (h.clone(), *r));
                            let ca = viewer::render_image_canvas(
                                ui,
                                ctx,
                                tex,
                                &mut self.viewer,
                                self.borderless,
                                false,
                                false,
                                self.show_checkerboard,
                                wheel_switch,
                                false,
                                &self.ai_profile.enabled_providers(),
                                detail_overlay_opt.as_ref().map(|(h, r)| (h, *r)),
                                active_path
                                    .as_ref()
                                    .is_some_and(|p| self.favorites.contains(p)),
                            );
                            self.update_detail_tile(ctx, ak);
                            self.handle_canvas_action(ctx, ca, active_path.as_ref());
                        } else if let Some(ref path) = active_path {
                            if let Some(err) = self.cache.get_error(path, self.current_page) {
                                ui.centered_and_justified(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!("{}{err}", crate::i18n::t("加载失败：", "Load failed: ")))
                                            .color(Color32::from_rgb(248, 113, 113)),
                                    );
                                });
                            } else {
                                self.cache.prefetch_window(
                                    &self.files,
                                    self.current_index,
                                    self.current_page,
                                );
                                if let Some(thumb) = self.thumb_textures.get(path) {
                                    let ca = viewer::render_image_canvas(
                                        ui,
                                        ctx,
                                        thumb,
                                        &mut self.viewer,
                                        self.borderless,
                                        true,
                                        false,
                                        self.show_checkerboard,
                                        wheel_switch,
                                        false,
                                        &self.ai_profile.enabled_providers(),
                                        None,
                                        active_path
                                            .as_ref()
                                            .is_some_and(|p| self.favorites.contains(p)),
                                    );
                                    self.handle_canvas_action(ctx, ca, Some(path));
                                } else {
                                    ui.centered_and_justified(|ui| {
                                        ui.spinner();
                                    });
                                }
                            }
                        }
                    });
                self.edit_session = if exit_edit { None } else { edit_session_opt };
                if let Some(p) = saved_overwrite_path {
                    self.full_textures.retain(|k, _| k.path != p);
                    self.thumb_textures.remove(&p);
                    self.cache.request_full_with_priority(&p, 0, true);
                }
            });

        if self.window_kind == WindowKind::StandaloneViewer && self.borderless {
            self.show_borderless_hover_controls(ctx);
        }

        if self.last_ipc_poll.elapsed().as_millis() >= 250 {
            self.last_ipc_poll = std::time::Instant::now();
            let is_viewer = self.window_kind == WindowKind::StandaloneViewer;
            if let Some(payload) = crate::win_shell::poll_ipc_payload(is_viewer) {
                if let Some(path_str) = payload.strip_prefix("file:") {
                    self.open_file(PathBuf::from(path_str));
                } else if let Some(rest) = payload.strip_prefix("dir:") {
                    if let Some((rec_flag, dir_str)) = rest.split_once(':') {
                        self.force_home = false;
                        self.library_tab = LibraryTab::Folders;
                        self.open_dir_with_cap(
                            PathBuf::from(dir_str),
                            rec_flag == "1" || self.recursive_default,
                            true,
                        );
                    }
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }

        if self.window_kind == WindowKind::Main {
            let scanning = self
                .device_scanner
                .is_running
                .load(std::sync::atomic::Ordering::Relaxed);
            if scanning && self.last_timeline_refresh.elapsed().as_secs() >= 2 {
                if let Ok(db) = LibraryDb::open() {
                    self.timeline_records = db.query_timeline(1_000_000);
                }
                self.last_timeline_refresh = std::time::Instant::now();
            } else if !scanning
                && self.last_timeline_refresh.elapsed().as_secs_f32() >= 1.5
                && device_scanner::take_library_dirty()
            {
                if let Ok(db) = LibraryDb::open() {
                    self.timeline_records = db.query_timeline(1_000_000);
                }
                if self.library_tab == LibraryTab::Folders && !self.embedded_viewer {
                    if let Some(ref dir) = self.current_dir {
                        self.files = scanner::scan_directory(dir, self.recursive_active);
                        scanner::sort_files(&mut self.files, self.sort_by);
                    }
                }
                self.last_timeline_refresh = std::time::Instant::now();
            }
            // 扫描完成自动刷新、展开左侧视图信息栏并进入时间线视图
            if self.was_scanning && !scanning {
                if let Ok(db) = LibraryDb::open() {
                    self.timeline_records = db.query_timeline(1_000_000);
                }
                self.show_dir_tree = true;
                self.save_config();
                self.library_tab = LibraryTab::Timeline;
                self.embedded_viewer = false;
            }
            self.was_scanning = scanning;
        }

        if self.show_info {
            let prop_target = self.properties_path.as_ref().or(active_path.as_ref());
            if let Some(path) = prop_target {
                let decoded = self
                    .cache
                    .get_full(path, self.current_page)
                    .map(|arc| arc.as_ref());
                info_panel::show_info_panel(
                    ctx,
                    path,
                    decoded,
                    &mut self.show_info,
                    self.info_just_opened,
                );
            }
        }
        if !self.show_info {
            self.properties_path = None;
        }
        self.info_just_opened = false;

        let prev_dock = self.filmstrip_dock;
        let prev_recursive = self.recursive_default;
        let prev_avoid_cloud = self.avoid_network_and_cloud;
        if let Some(ref mut es) = self.edit_session {
            editor::show_history_panel(ctx, es);
        }

        let mut on_check_update = false;
        let prev_icc = self.enable_icc_color_mgmt;
        if settings_panel::show_settings_panel(
            ctx,
            &mut self.show_settings,
            &mut self.theme_mode,
            &mut self.custom_accent,
            &mut self.custom_palette,
            &mut self.startup_screen,
            &mut self.filmstrip_dock,
            &mut self.gallery_layout,
            &mut self.show_dir_tree,
            &mut self.recursive_default,
            &mut self.filter_small_images,
            &mut self.min_image_edge,
            &mut self.min_image_kb,
            &mut self.filter_corrupt_images,
            &mut self.avoid_network_and_cloud,
            &mut self.allow_cloud_thumb_download,
            &mut self.custom_excluded_dirs,
            &mut self.wheel_switch_image,
            &mut self.enable_icc_color_mgmt,
            &mut self.language,
            &mut self.auto_check_updates,
            &mut self.update_status_msg,
            &mut on_check_update,
            &mut self.hidden_dirs,
            &mut self.ai_profile,
            &mut self.shell_status_msg,
        ) {
            if self.enable_icc_color_mgmt != prev_icc {
                crate::color_mgmt::set_icc_enabled(self.enable_icc_color_mgmt);
                self.full_textures.clear();
            }
            self.dir_tree.set_hidden_dirs(&self.hidden_dirs);
            self.save_config();
            if self.recursive_default != prev_recursive {
                self.recursive_active = self.recursive_default;
                if let Some(dir) = self.current_dir.clone() {
                    self.select_dir_in_tree(dir);
                }
            }
            if self.avoid_network_and_cloud && !prev_avoid_cloud {
                if let Ok(mut db) = LibraryDb::open() {
                    db.prune_excluded(true);
                    self.timeline_records = db.query_timeline(1_000_000);
                }
            }
        }
        if on_check_update {
            crate::updater::spawn_check_update(self.update_tx.clone(), 0);
        }

        // 轮询后台 GitHub 更新检查结果
        while let Ok(res) = self.update_rx.try_recv() {
            match res {
                crate::updater::UpdateCheckResult::Available(info) => {
                    self.update_status_msg = Some(if crate::i18n::is_english() {
                        format!("New version {} available", info.version)
                    } else {
                        format!("发现新版本 {}", info.version)
                    });
                    self.available_update = Some(info);
                }
                crate::updater::UpdateCheckResult::UpToDate => {
                    self.update_status_msg = Some(
                        crate::i18n::t("已是最新版本", "Up to date").to_owned(),
                    );
                }
                crate::updater::UpdateCheckResult::Failed(_) => {
                    self.update_status_msg = Some(
                        crate::i18n::t("检查更新失败", "Update check failed").to_owned(),
                    );
                }
            }
        }

        if self.dedup_state.poll_events() {
            ctx.request_repaint();
        }
        // 轮询异步批量删除回收站事件（分块更新 UI，绝不卡住主线程）
        let mut del_chunks: Vec<(Vec<PathBuf>, usize)> = Vec::new();
        let mut del_finished: Option<(usize, usize)> = None;
        if let Some(ref drx) = self.dedup_state.delete_rx {
            while let Ok(ev) = drx.try_recv() {
                match ev {
                    dedup_window::DedupDeleteEvent::ChunkDone { deleted, failed } => {
                        del_chunks.push((deleted, failed));
                    }
                    dedup_window::DedupDeleteEvent::Finished {
                        total_deleted,
                        total_failed,
                    } => {
                        del_finished = Some((total_deleted, total_failed));
                    }
                }
            }
        }
        for (deleted, failed) in del_chunks {
            self.dedup_state.delete_done += deleted.len() + failed;
            if !deleted.is_empty() {
                let del_set: HashSet<&PathBuf> = deleted.iter().collect();
                for p in &deleted {
                    self.cache.invalidate_path(p);
                }
                self.timeline_records.retain(|r| !del_set.contains(&r.path));
                self.files.retain(|p| !del_set.contains(p));
                self.selected_paths.retain(|p| !del_set.contains(p));
                self.favorites.retain(|p| !del_set.contains(p));
                self.thumb_textures.retain(|p, _| !del_set.contains(p));
                self.full_textures.retain(|k, _| !del_set.contains(&k.path));
                if self.files.is_empty() {
                    self.current_index = 0;
                    self.embedded_viewer = false;
                } else {
                    self.current_index = self.current_index.min(self.files.len() - 1);
                }
                self.dedup_state.prune_deleted(&deleted);
            }
            ctx.request_repaint();
        }
        if let Some((total_deleted, total_failed)) = del_finished {
            self.dedup_state.deleting = false;
            self.dedup_state.delete_rx = None;
            if total_failed > 0 {
                self.show_toast(format!(
                    "{} {} {}（{} {}）",
                    crate::i18n::t("已移入回收站", "Moved to Recycle Bin"),
                    total_deleted,
                    crate::i18n::t("张图片", "images"),
                    crate::i18n::t("失败", "failed"),
                    total_failed
                ));
            } else {
                self.show_toast(format!(
                    "{} {} {}",
                    crate::i18n::t("已移入回收站", "Moved to Recycle Bin"),
                    total_deleted,
                    crate::i18n::t("张图片", "images")
                ));
            }
            ctx.request_repaint();
        }
        let dedup_act = dedup_window::show_dedup_window(
            ctx,
            &mut self.dedup_state,
            self.current_dir.is_some(),
            &mut self.cache,
            &mut self.thumb_textures,
        );
        if dedup_act.start_scan {
            let candidates: Vec<PathBuf> = match self.dedup_state.scope {
                crate::dedup::DedupScope::CurrentFolder => self
                    .current_dir
                    .as_deref()
                    .map(|d| scanner::scan_directory(d, false))
                    .unwrap_or_default(),
                crate::dedup::DedupScope::CurrentFolderRecursive => self
                    .current_dir
                    .as_deref()
                    .map(|d| scanner::scan_directory(d, true))
                    .unwrap_or_default(),
                crate::dedup::DedupScope::WholeLibrary => {
                    if self.timeline_records.is_empty() {
                        if let Ok(db) = LibraryDb::open() {
                            self.timeline_records = db.query_timeline(1_000_000);
                        }
                    }
                    self.timeline_records.iter().map(|r| r.path.clone()).collect()
                }
            };
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (tx, rx) = crossbeam_channel::unbounded();
            self.dedup_state.cancel = cancel.clone();
            self.dedup_state.rx = Some(rx);
            self.dedup_state.scanning = true;
            self.dedup_state.groups.clear();
            self.dedup_state.confirm_delete = false;
            crate::dedup::spawn_dedup_scan(
                candidates,
                self.favorites.clone(),
                self.dedup_state.include_similar,
                self.dedup_state.level,
                self.dedup_state.protect_app_assets,
                cancel,
                tx,
                Some(ctx.clone()),
            );
        }
        if !dedup_act.delete_paths.is_empty() && !self.dedup_state.deleting {
            let paths = dedup_act.delete_paths;
            let total = paths.len();
            let (tx, rx) = crossbeam_channel::unbounded();
            self.dedup_state.deleting = true;
            self.dedup_state.delete_done = 0;
            self.dedup_state.delete_total = total;
            self.dedup_state.delete_rx = Some(rx);
            self.dedup_state.confirm_delete = false;
            let repaint_ctx = ctx.clone();
            std::thread::spawn(move || {
                let mut db = LibraryDb::open().ok();
                let mut total_deleted = 0usize;
                let mut total_failed = 0usize;
                for chunk in paths.chunks(50) {
                    let (deleted, failed) = if crate::win_shell::delete_batch_to_recycle_bin(chunk).is_ok() {
                        (chunk.to_vec(), 0usize)
                    } else {
                        let mut ok_list = Vec::new();
                        let mut fail_cnt = 0usize;
                        for p in chunk {
                            if crate::win_shell::delete_to_recycle_bin(p).is_ok() {
                                ok_list.push(p.clone());
                            } else {
                                fail_cnt += 1;
                            }
                        }
                        (ok_list, fail_cnt)
                    };
                    if let Some(ref mut db) = db {
                        db.remove_paths_batch(&deleted);
                    }
                    total_deleted += deleted.len();
                    total_failed += failed;
                    let _ = tx.send(dedup_window::DedupDeleteEvent::ChunkDone { deleted, failed });
                    repaint_ctx.request_repaint();
                }
                let _ = tx.send(dedup_window::DedupDeleteEvent::Finished {
                    total_deleted,
                    total_failed,
                });
                repaint_ctx.request_repaint();
            });
        }
        if let Some(p) = dedup_act.open_preview {
            spawn_new_viewer_window(&p);
        }
        if let Some(p) = dedup_act.reveal_in_explorer {
            crate::win_shell::reveal_in_explorer(&p);
        }

        if let Some(dir) = self.confirm_delete_dir.clone() {
            let mut keep_open = true;
            let mut do_delete = false;
            egui::Window::new(crate::i18n::t("确认删除文件夹", "Confirm Delete Folder"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .open(&mut keep_open)
                .show(ctx, |ui| {
                    ui.set_width(360.0);
                    ui.label(
                        egui::RichText::new(crate::i18n::t(
                            "将把以下文件夹及其所有内容移入系统回收站：",
                            "Move this folder and all its contents to Recycle Bin:",
                        ))
                        .size(12.5),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(dir.to_string_lossy())
                            .size(11.5)
                            .color(theme::text_muted()),
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(crate::i18n::t(
                                        "移入回收站",
                                        "Move to Recycle Bin",
                                    ))
                                    .color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(220, 38, 38))
                                .corner_radius(CornerRadius::same(6)),
                            )
                            .clicked()
                        {
                            do_delete = true;
                        }
                        if ui.button(crate::i18n::t("取消", "Cancel")).clicked() {
                            self.confirm_delete_dir = None;
                        }
                    });
                });
            if !keep_open {
                self.confirm_delete_dir = None;
            }
            if do_delete {
                self.confirm_delete_dir = None;
                match crate::win_shell::delete_to_recycle_bin(&dir) {
                    Ok(()) => {
                        if let Ok(db) = LibraryDb::open() {
                            db.remove_dir_prefix(&dir);
                        }
                        self.timeline_records.retain(|r| !r.path.starts_with(&dir));
                        self.favorites.retain(|p| !p.starts_with(&dir));
                        self.files.retain(|p| !p.starts_with(&dir));
                        self.selected_paths.retain(|p| !p.starts_with(&dir));
                        if self.current_dir.as_ref().is_some_and(|c| c.starts_with(&dir)) {
                            self.current_dir = None;
                            self.embedded_viewer = false;
                        }
                        if let Some(parent) = dir.parent() {
                            self.dir_tree.reprobe_dir(parent);
                        }
                        self.show_toast(crate::i18n::t(
                            "已将文件夹移入回收站",
                            "Folder moved to Recycle Bin",
                        ));
                    }
                    Err(e) => {
                        self.show_toast(format!(
                            "{}: {e}",
                            crate::i18n::t("删除文件夹失败", "Failed to delete folder")
                        ));
                    }
                }
            }
        }

        if let Some((msg, shown_at)) = self.toast_msg.clone() {
            let elapsed = shown_at.elapsed().as_secs_f32();
            let duration = 2.0_f32;
            if elapsed >= duration {
                self.toast_msg = None;
            } else {
                let fade = if elapsed > duration - 0.35 {
                    ((duration - elapsed) / 0.35).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let alpha = (fade * 240.0) as u8;
                egui::Area::new(egui::Id::new("rupic_toast"))
                    .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -56.0))
                    .order(egui::Order::Foreground)
                    .interactable(false)
                    .show(ctx, |ui| {
                        let bg = theme::bg_surface();
                        let fg = theme::text_primary();
                        egui::Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), alpha))
                            .stroke(Stroke::new(
                                1.0_f32,
                                Color32::from_rgba_unmultiplied(
                                    theme::accent().r(),
                                    theme::accent().g(),
                                    theme::accent().b(),
                                    (fade * 180.0) as u8,
                                ),
                            ))
                            .corner_radius(CornerRadius::same(16))
                            .inner_margin(Margin::symmetric(16, 8))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(msg).size(12.5).color(
                                        Color32::from_rgba_unmultiplied(
                                            fg.r(),
                                            fg.g(),
                                            fg.b(),
                                            (fade * 255.0) as u8,
                                        ),
                                    ),
                                );
                            });
                    });
                ctx.request_repaint_after(std::time::Duration::from_millis(32));
            }
        }

        // 右下角更新提示卡片（遵循 RuPic 主题风格）
        if let Some(info) = self.available_update.clone() {
            let mut dismiss = false;
            egui::Area::new(egui::Id::new("rupic_update_toast"))
                .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -48.0))
                .order(egui::Order::Foreground)
                .fade_in(false)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(theme::bg_surface())
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(14))
                        .stroke(Stroke::new(1.0_f32, theme::border_subtle()))
                        .show(ui, |ui| {
                            ui.set_width(272.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(crate::i18n::t(
                                        "发现新版本",
                                        "Update Available",
                                    ))
                                    .size(13.5)
                                    .strong()
                                    .color(theme::text_primary()),
                                );
                                ui.label(
                                    egui::RichText::new(&info.version)
                                        .size(12.5)
                                        .strong()
                                        .color(theme::accent()),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if icons::win_close_button(ui).clicked() {
                                            dismiss = true;
                                        }
                                    },
                                );
                            });
                            if !info.notes.is_empty() {
                                ui.add_space(6.0);
                                ui.label(
                                    egui::RichText::new(&info.notes)
                                        .size(11.5)
                                        .color(theme::text_muted()),
                                );
                            }
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                if theme::pill_button(
                                    ui,
                                    crate::i18n::t("前往下载", "Download"),
                                    true,
                                )
                                .clicked()
                                {
                                    crate::updater::open_url_in_browser(&info.url);
                                    dismiss = true;
                                }
                                if theme::pill_button(
                                    ui,
                                    crate::i18n::t("稍后提醒", "Later"),
                                    false,
                                )
                                .clicked()
                                {
                                    dismiss = true;
                                }
                            });
                        });
                });
            if dismiss {
                self.available_update = None;
            }
        }
        if self.filmstrip_dock != prev_dock {
            self.scroll_filmstrip_to_active = true;
        }

        // 首次扫描过滤确认弹窗
        if self.show_scan_prompt {
            let mut keep_open = self.show_scan_prompt;
            let mut start_now = false;
            egui::Window::new(crate::i18n::t("首次扫描选项", "First Scan Options"))
                .open(&mut keep_open)
                .collapsible(false)
                .resizable(false)
                .default_width(320.0)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .frame(
                    egui::Frame::new()
                        .fill(theme::bg_surface_translucent())
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(16))
                        .stroke(Stroke::new(1.0_f32, theme::border_subtle())),
                )
                .show(ctx, |ui| {
                    ui.label(
                        egui::RichText::new(crate::i18n::t("开始全设备扫描前，请选择过滤选项（后续可在设置面板中随时修改）：", "Choose filter options before scanning (editable in Settings):"))
                            .size(12.0)
                            .color(theme::text_muted()),
                    );
                    ui.add_space(10.0);
                    ui.checkbox(&mut self.filter_small_images, crate::i18n::t("过滤小图片（< 15 KB 或 < 128×128）", "Filter small images (< 15 KB or < 128×128)"));
                    ui.checkbox(&mut self.filter_corrupt_images, crate::i18n::t("过滤已损坏的图片", "Filter corrupted images"));
                    ui.checkbox(
                        &mut self.avoid_network_and_cloud,
                        crate::i18n::t("避开网络位置与云端占位文件（OneDrive 等）", "Skip network & cloud placeholders (OneDrive, etc.)"),
                    );
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if theme::pill_button(ui, crate::i18n::t("  开始扫描  ", "  Start Scan  "), true).clicked() {
                            start_now = true;
                        }
                        if theme::pill_button(ui, crate::i18n::t("  取消  ", "  Cancel  "), false).clicked() {
                            self.show_scan_prompt = false;
                        }
                    });
                });
            if !keep_open {
                self.show_scan_prompt = false;
            }
            if start_now {
                self.show_scan_prompt = false;
                self.has_scanned_once = true;
                self.save_config();
                let opts = self.scan_options();
                self.library_tab = LibraryTab::Timeline;
                self.device_scanner.start_full_scan(opts.clone());
                device_scanner::ensure_watchers_started(opts);
            }
        }
    }
}
