use std::path::PathBuf;

use crate::i18n::Language;
use crate::ui::filmstrip::DockSide;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GalleryLayout {
    Grid,
    Masonry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    NameAsc,
    NameDesc,
    DateDesc,
    DateAsc,
    SizeDesc,
    SizeAsc,
}

impl Default for SortBy {
    fn default() -> Self {
        Self::NameAsc
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartupScreen {
    Remember,
    Home,
    Library,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastView {
    Home,
    Timeline,
    Folders,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    CurrentFolder,
    WholeLibrary,
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub filmstrip_dock: DockSide,
    pub recursive_default: bool,
    pub gallery_layout: GalleryLayout,
    pub sort_by: SortBy,
    pub thumb_size: f32,
    pub show_dir_tree: bool,
    pub has_scanned_once: bool,
    pub filter_small_images: bool,
    pub min_image_edge: u32,
    pub min_image_kb: u64,
    pub filter_corrupt_images: bool,
    pub avoid_network_and_cloud: bool,
    pub allow_cloud_thumb_download: bool,
    pub custom_excluded_dirs: Vec<PathBuf>,
    pub wheel_switch_image: bool,
    pub enable_icc_color_mgmt: bool,
    pub language: Language,
    pub auto_check_updates: bool,
    pub startup_screen: StartupScreen,
    pub last_view: LastView,
    pub hidden_dirs: Vec<PathBuf>,
    pub ai_endpoint: String,
    pub ai_model: String,
    pub ai_api_key: String,
    pub ai_auto_launch: bool,
    pub theme_mode: ThemeMode,
    pub custom_accent: Option<(u8, u8, u8)>,
    pub custom_palette: Vec<(u8, u8, u8)>,
    pub last_dir: Option<PathBuf>,
    pub recent_paths: Vec<PathBuf>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            filmstrip_dock: DockSide::Bottom,
            recursive_default: false,
            gallery_layout: GalleryLayout::Grid,
            sort_by: SortBy::NameAsc,
            thumb_size: 176.0,
            show_dir_tree: true,
            has_scanned_once: false,
            filter_small_images: true,
            min_image_edge: 128,
            min_image_kb: 15,
            filter_corrupt_images: true,
            avoid_network_and_cloud: true,
            allow_cloud_thumb_download: true,
            custom_excluded_dirs: Vec::new(),
            wheel_switch_image: false,
            enable_icc_color_mgmt: true,
            language: Language::System,
            auto_check_updates: true,
            startup_screen: StartupScreen::Remember,
            last_view: LastView::Home,
            hidden_dirs: Vec::new(),
            ai_endpoint: "http://127.0.0.1:8080/v1/chat/completions".to_owned(),
            ai_model: "qwen3.5-VL-9b".to_owned(),
            ai_api_key: "sk-local".to_owned(),
            ai_auto_launch: true,
            theme_mode: ThemeMode::System,
            custom_accent: None,
            custom_palette: Vec::new(),
            last_dir: None,
            recent_paths: Vec::new(),
        }
    }
}

impl AppConfig {
    pub fn config_path() -> Option<PathBuf> {
        let base = std::env::var_os("APPDATA")?;
        Some(PathBuf::from(base).join("RuPic").join("config.ini"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse(&text)
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, self.serialize());
    }

    pub fn serialize(&self) -> String {
        let dock = match self.filmstrip_dock {
            DockSide::Top => "top",
            DockSide::Bottom => "bottom",
            DockSide::Left => "left",
            DockSide::Right => "right",
        };
        let layout = match self.gallery_layout {
            GalleryLayout::Grid => "grid",
            GalleryLayout::Masonry => "masonry",
        };
        let sort_str = match self.sort_by {
            SortBy::NameAsc => "name_asc",
            SortBy::NameDesc => "name_desc",
            SortBy::DateDesc => "date_desc",
            SortBy::DateAsc => "date_asc",
            SortBy::SizeDesc => "size_desc",
            SortBy::SizeAsc => "size_asc",
        };
        let last_dir = self
            .last_dir
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();

        let theme_str = match self.theme_mode {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        };
        let startup_str = match self.startup_screen {
            StartupScreen::Remember => "none",
            StartupScreen::Home => "home",
            StartupScreen::Library => "library",
        };
        let last_view_str = match self.last_view {
            LastView::Home => "home",
            LastView::Timeline => "timeline",
            LastView::Folders => "folders",
        };
        let accent_str = self
            .custom_accent
            .map(|(r, g, b)| format!("{r},{g},{b}"))
            .unwrap_or_default();
        let lang_str = match self.language {
            Language::System => "system",
            Language::ZhCn => "zh",
            Language::EnUs => "en",
        };
        let mut out = format!(
            "filmstrip_dock={dock}\nrecursive_default={}\ngallery_layout={layout}\nsort_by={sort_str}\nthumb_size={:.1}\nshow_dir_tree={}\nhas_scanned_once={}\nfilter_small_images={}\nmin_image_edge={}\nmin_image_kb={}\nfilter_corrupt_images={}\navoid_network_and_cloud={}\nallow_cloud_thumb_download={}\nwheel_switch_image={}\nenable_icc_color_mgmt={}\nlanguage={lang_str}\nauto_check_updates={}\nstartup_screen={startup_str}\nlast_view={last_view_str}\nai_endpoint={}\nai_model={}\nai_api_key={}\nai_auto_launch={}\ntheme_mode={theme_str}\ncustom_accent={accent_str}\nlast_dir={last_dir}\n",
            self.recursive_default,
            self.thumb_size,
            self.show_dir_tree,
            self.has_scanned_once,
            self.filter_small_images,
            self.min_image_edge,
            self.min_image_kb,
            self.filter_corrupt_images,
            self.avoid_network_and_cloud,
            self.allow_cloud_thumb_download,
            self.wheel_switch_image,
            self.enable_icc_color_mgmt,
            self.auto_check_updates,
            self.ai_endpoint,
            self.ai_model,
            self.ai_api_key,
            self.ai_auto_launch,
        );
        for d in &self.custom_excluded_dirs {
            out.push_str("excluded_dir=");
            out.push_str(&d.to_string_lossy());
            out.push('\n');
        }
        for &(r, g, b) in &self.custom_palette {
            out.push_str(&format!("palette={r},{g},{b}\n"));
        }
        for d in &self.hidden_dirs {
            out.push_str("hidden_dir=");
            out.push_str(&d.to_string_lossy());
            out.push('\n');
        }
        for p in self.recent_paths.iter().take(10) {
            out.push_str("recent=");
            out.push_str(&p.to_string_lossy());
            out.push('\n');
        }
        out
    }

    pub fn parse(text: &str) -> Self {
        let mut cfg = Self::default();
        for line in text.lines() {
            let line = line.trim();
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k.trim() {
                "filmstrip_dock" => {
                    cfg.filmstrip_dock = match v.trim() {
                        "top" => DockSide::Top,
                        "left" => DockSide::Left,
                        "right" => DockSide::Right,
                        _ => DockSide::Bottom,
                    };
                }
                "recursive_default" => {
                    cfg.recursive_default = v.trim() == "true";
                }
                "gallery_layout" => {
                    cfg.gallery_layout = match v.trim() {
                        "masonry" => GalleryLayout::Masonry,
                        _ => GalleryLayout::Grid,
                    };
                }
                "sort_by" => {
                    cfg.sort_by = match v.trim() {
                        "name_desc" => SortBy::NameDesc,
                        "date_desc" => SortBy::DateDesc,
                        "date_asc" => SortBy::DateAsc,
                        "size_desc" => SortBy::SizeDesc,
                        "size_asc" => SortBy::SizeAsc,
                        _ => SortBy::NameAsc,
                    };
                }
                "thumb_size" => {
                    if let Ok(n) = v.trim().parse::<f32>() {
                        cfg.thumb_size = n.clamp(110.0, 320.0);
                    }
                }
                "show_dir_tree" => {
                    cfg.show_dir_tree = v.trim() != "false";
                }
                "has_scanned_once" => {
                    cfg.has_scanned_once = v.trim() == "true";
                }
                "filter_small_images" => {
                    cfg.filter_small_images = v.trim() != "false";
                }
                "min_image_edge" => {
                    if let Ok(n) = v.trim().parse::<u32>() {
                        cfg.min_image_edge = n.clamp(16, 2048);
                    }
                }
                "min_image_kb" => {
                    if let Ok(n) = v.trim().parse::<u64>() {
                        cfg.min_image_kb = n.clamp(0, 10_240);
                    }
                }
                "excluded_dir" => {
                    let s = v.trim();
                    if !s.is_empty() {
                        let p = PathBuf::from(s);
                        if !cfg.custom_excluded_dirs.contains(&p) {
                            cfg.custom_excluded_dirs.push(p);
                        }
                    }
                }
                "filter_corrupt_images" => {
                    cfg.filter_corrupt_images = v.trim() != "false";
                }
                "avoid_network_and_cloud" => {
                    cfg.avoid_network_and_cloud = v.trim() != "false";
                }
                "allow_cloud_thumb_download" => {
                    cfg.allow_cloud_thumb_download = v.trim() != "false";
                }
                "wheel_switch_image" => {
                    cfg.wheel_switch_image = v.trim() == "true";
                }
                "enable_icc_color_mgmt" => {
                    cfg.enable_icc_color_mgmt = v.trim() != "false";
                }
                "language" => {
                    cfg.language = match v.trim() {
                        "zh" => Language::ZhCn,
                        "en" => Language::EnUs,
                        _ => Language::System,
                    };
                }
                "auto_check_updates" => {
                    cfg.auto_check_updates = v.trim() != "false";
                }
                "startup_screen" => {
                    cfg.startup_screen = match v.trim() {
                        "home" => StartupScreen::Home,
                        "library" => StartupScreen::Library,
                        _ => StartupScreen::Remember,
                    };
                }
                "last_view" => {
                    cfg.last_view = match v.trim() {
                        "timeline" => LastView::Timeline,
                        "folders" => LastView::Folders,
                        _ => LastView::Home,
                    };
                }
                "palette" => {
                    let parts: Vec<&str> = v.trim().split(',').collect();
                    if parts.len() == 3 {
                        if let (Ok(r), Ok(g), Ok(b)) = (
                            parts[0].trim().parse::<u8>(),
                            parts[1].trim().parse::<u8>(),
                            parts[2].trim().parse::<u8>(),
                        ) {
                            if !cfg.custom_palette.contains(&(r, g, b)) {
                                cfg.custom_palette.push((r, g, b));
                            }
                        }
                    }
                }
                "hidden_dir" => {
                    let s = v.trim();
                    if !s.is_empty() {
                        let p = PathBuf::from(s);
                        if !cfg.hidden_dirs.contains(&p) {
                            cfg.hidden_dirs.push(p);
                        }
                    }
                }
                "ai_endpoint" => {
                    let s = v.trim();
                    if !s.is_empty() {
                        cfg.ai_endpoint = s.to_owned();
                    }
                }
                "ai_model" => {
                    let s = v.trim();
                    if !s.is_empty() {
                        cfg.ai_model = s.to_owned();
                    }
                }
                "ai_api_key" => {
                    cfg.ai_api_key = v.trim().to_owned();
                }
                "ai_auto_launch" => {
                    cfg.ai_auto_launch = v.trim() != "false";
                }
                "theme_mode" => {
                    cfg.theme_mode = match v.trim() {
                        "light" => ThemeMode::Light,
                        "dark" => ThemeMode::Dark,
                        _ => ThemeMode::System,
                    };
                }
                "custom_accent" => {
                    let s = v.trim();
                    let parts: Vec<&str> = s.split(',').collect();
                    if parts.len() == 3 {
                        if let (Ok(r), Ok(g), Ok(b)) = (
                            parts[0].trim().parse::<u8>(),
                            parts[1].trim().parse::<u8>(),
                            parts[2].trim().parse::<u8>(),
                        ) {
                            cfg.custom_accent = Some((r, g, b));
                        }
                    }
                }
                "last_dir" => {
                    let s = v.trim();
                    if !s.is_empty() {
                        let p = PathBuf::from(s);
                        if p.is_dir() {
                            cfg.last_dir = Some(p);
                        }
                    }
                }
                "recent" => {
                    let s = v.trim();
                    if !s.is_empty() && cfg.recent_paths.len() < 10 {
                        let p = PathBuf::from(s);
                        if !cfg.recent_paths.contains(&p) {
                            cfg.recent_paths.push(p);
                        }
                    }
                }
                _ => {}
            }
        }
        cfg
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_roundtrip() {
        let cfg = AppConfig {
            filmstrip_dock: DockSide::Left,
            recursive_default: true,
            gallery_layout: GalleryLayout::Masonry,
            sort_by: SortBy::DateDesc,
            thumb_size: 220.5,
            show_dir_tree: false,
            has_scanned_once: true,
            filter_small_images: false,
            min_image_edge: 256,
            min_image_kb: 32,
            filter_corrupt_images: true,
            avoid_network_and_cloud: false,
            allow_cloud_thumb_download: true,
            custom_excluded_dirs: vec![PathBuf::from(r"D:\Cache")],
            wheel_switch_image: true,
            enable_icc_color_mgmt: false,
            language: Language::EnUs,
            auto_check_updates: false,
            startup_screen: StartupScreen::Remember,
            last_view: LastView::Folders,
            hidden_dirs: vec![PathBuf::from(r"C:\Secret")],
            ai_endpoint: "http://127.0.0.1:8080/v1/chat/completions".to_owned(),
            ai_model: "qwen3.5-VL-9b".to_owned(),
            ai_api_key: "sk-local".to_owned(),
            ai_auto_launch: true,
            theme_mode: ThemeMode::Light,
            custom_accent: Some((168, 85, 247)),
            custom_palette: vec![(12, 34, 56)],
            last_dir: None,
            recent_paths: vec![
                PathBuf::from(r"C:\Photos\sample.png"),
                PathBuf::from(r"C:\Photos\Album"),
            ],
        };
        let parsed = AppConfig::parse(&cfg.serialize());
        assert_eq!(parsed.filmstrip_dock, DockSide::Left);
        assert!(parsed.recursive_default);
        assert_eq!(parsed.gallery_layout, GalleryLayout::Masonry);
        assert_eq!(parsed.sort_by, SortBy::DateDesc);
        assert!((parsed.thumb_size - 220.5).abs() < 0.1);
        assert!(!parsed.show_dir_tree);
        assert!(parsed.has_scanned_once);
        assert!(!parsed.filter_small_images);
        assert_eq!(parsed.min_image_edge, 256);
        assert_eq!(parsed.min_image_kb, 32);
        assert_eq!(parsed.custom_excluded_dirs, vec![PathBuf::from(r"D:\Cache")]);
        assert!(parsed.filter_corrupt_images);
        assert!(!parsed.avoid_network_and_cloud);
        assert!(parsed.wheel_switch_image);
        assert!(!parsed.enable_icc_color_mgmt);
        assert_eq!(parsed.language, Language::EnUs);
        assert!(!parsed.auto_check_updates);
        assert_eq!(parsed.startup_screen, StartupScreen::Remember);
        assert_eq!(parsed.last_view, LastView::Folders);
        assert_eq!(parsed.hidden_dirs, vec![PathBuf::from(r"C:\Secret")]);
        assert_eq!(parsed.theme_mode, ThemeMode::Light);
        assert_eq!(parsed.recent_paths.len(), 2);
        assert_eq!(parsed.recent_paths[0], PathBuf::from(r"C:\Photos\sample.png"));
        assert_eq!(parsed.recent_paths[1], PathBuf::from(r"C:\Photos\Album"));
    }
}
