use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;

use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke, Vec2};

use crate::config::ThemeMode;

static SYSTEM_ACCENT: OnceLock<Color32> = OnceLock::new();
/// 0 = 跟随系统主题色，非 0 = 0x01_RR_GG_BB 自定义主题色
static CUSTOM_ACCENT: AtomicU32 = AtomicU32::new(0);
static IS_LIGHT: AtomicBool = AtomicBool::new(false);

pub fn init_system_accent() {
    let color = crate::win_shell::get_system_accent_color()
        .map(|(r, g, b)| Color32::from_rgb(r, g, b))
        .unwrap_or(Color32::from_rgb(96, 165, 250));
    let _ = SYSTEM_ACCENT.set(color);
}

pub fn set_custom_accent(ctx: &egui::Context, color: Option<(u8, u8, u8)>) {
    let packed = match color {
        Some((r, g, b)) => 0x0100_0000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32),
        None => 0,
    };
    CUSTOM_ACCENT.store(packed, Ordering::Relaxed);
    apply_theme(ctx);
}

pub fn is_light() -> bool {
    IS_LIGHT.load(Ordering::Relaxed)
}

pub fn set_theme_mode(ctx: &egui::Context, mode: ThemeMode) {
    let light = match mode {
        ThemeMode::System => crate::win_shell::is_system_light_theme(),
        ThemeMode::Light => true,
        ThemeMode::Dark => false,
    };
    IS_LIGHT.store(light, Ordering::Relaxed);
    apply_theme(ctx);
}

pub fn bg_canvas() -> Color32 {
    if is_light() {
        Color32::from_rgb(245, 246, 248)
    } else {
        Color32::from_rgb(20, 20, 24)
    }
}

pub fn bg_surface() -> Color32 {
    if is_light() {
        Color32::from_rgb(255, 255, 255)
    } else {
        Color32::from_rgb(30, 30, 34)
    }
}

pub fn bg_surface_translucent() -> Color32 {
    if is_light() {
        Color32::from_rgba_unmultiplied(255, 255, 255, 238)
    } else {
        Color32::from_rgba_premultiplied(21, 21, 25, 224)
    }
}

pub fn bg_pill() -> Color32 {
    if is_light() {
        Color32::from_rgb(237, 238, 242)
    } else {
        Color32::from_rgb(42, 42, 48)
    }
}

pub fn bg_pill_hover() -> Color32 {
    if is_light() {
        Color32::from_rgb(224, 227, 235)
    } else {
        Color32::from_rgb(54, 54, 62)
    }
}

pub fn bg_keycap() -> Color32 {
    if is_light() {
        Color32::from_rgb(232, 234, 239)
    } else {
        Color32::from_rgb(48, 48, 56)
    }
}

pub fn border_subtle() -> Color32 {
    if is_light() {
        Color32::from_rgb(220, 223, 230)
    } else {
        Color32::from_rgb(48, 48, 56)
    }
}

pub fn text_primary() -> Color32 {
    if is_light() {
        Color32::from_rgb(24, 24, 27)
    } else {
        Color32::from_rgb(244, 244, 245)
    }
}

pub fn text_muted() -> Color32 {
    if is_light() {
        Color32::from_rgb(107, 114, 128)
    } else {
        Color32::from_rgb(156, 163, 175)
    }
}

pub fn card_placeholder() -> Color32 {
    if is_light() {
        Color32::from_rgb(230, 232, 238)
    } else {
        Color32::from_rgb(32, 32, 38)
    }
}

pub fn tree_line_color() -> Color32 {
    if is_light() {
        Color32::from_rgb(196, 201, 212)
    } else {
        Color32::from_rgb(74, 78, 88)
    }
}

/// 文件夹图标颜色：浅色主题下使用 Windows 经典黄色，深色主题下使用白色
pub fn folder_icon_color() -> Color32 {
    if is_light() {
        Color32::from_rgb(245, 184, 46)
    } else {
        Color32::WHITE
    }
}

/// 全局高亮色（自定义优先，否则跟随 Windows 系统主题色）
pub fn accent() -> Color32 {
    let packed = CUSTOM_ACCENT.load(Ordering::Relaxed);
    if packed != 0 {
        let r = ((packed >> 16) & 0xFF) as u8;
        let g = ((packed >> 8) & 0xFF) as u8;
        let b = (packed & 0xFF) as u8;
        return Color32::from_rgb(r, g, b);
    }
    *SYSTEM_ACCENT.get_or_init(|| Color32::from_rgb(96, 165, 250))
}

/// 基于主题色混合出的高亮底色
pub fn accent_bg() -> Color32 {
    let a = accent();
    let bg = bg_surface();
    let w = if is_light() { 0.18 } else { 0.28 };
    let mix = |fg: u8, b: u8| -> u8 {
        ((fg as f32 * w) + (b as f32 * (1.0 - w))).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(mix(a.r(), bg.r()), mix(a.g(), bg.g()), mix(a.b(), bg.b()))
}

/// 在 Windows 11 上启用 DWM 原生圆角窗口
#[cfg(target_os = "windows")]
pub fn apply_win11_rounded_corners(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dw_attribute: u32,
            pv_attribute: *const core::ffi::c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_ROUND: u32 = 2;

    if let Ok(handle) = cc.window_handle() {
        if let RawWindowHandle::Win32(win32) = handle.as_raw() {
            let hwnd = win32.hwnd.get();
            let pref = DWMWCP_ROUND;
            unsafe {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&pref as *const u32).cast(),
                    std::mem::size_of::<u32>() as u32,
                );
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn apply_win11_rounded_corners(_cc: &eframe::CreationContext<'_>) {}

/// 应用浅色/深色主题
pub fn apply_theme(ctx: &egui::Context) {
    let mut visuals = if is_light() {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.window_fill = bg_surface();
    visuals.panel_fill = bg_surface();
    visuals.extreme_bg_color = bg_canvas();
    visuals.window_corner_radius = CornerRadius::same(10);
    visuals.window_stroke = Stroke::new(1.0_f32, border_subtle());
    visuals.selection.bg_fill = accent_bg();
    visuals.selection.stroke = Stroke::new(1.0_f32, accent());

    visuals.widgets.inactive.bg_fill = bg_pill();
    visuals.widgets.inactive.weak_bg_fill = bg_pill();
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, text_primary());

    visuals.widgets.hovered.bg_fill = bg_pill_hover();
    visuals.widgets.hovered.weak_bg_fill = bg_pill_hover();
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, border_subtle());
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, text_primary());

    visuals.widgets.active.bg_fill = accent_bg();
    visuals.widgets.active.weak_bg_fill = accent_bg();
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, text_primary());

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(6.0, 4.0);
    style.spacing.button_padding = Vec2::new(9.0, 4.0);
    ctx.set_style(style);
}

/// 渲染底部快捷键键帽
pub fn keycap(ui: &mut egui::Ui, label: &str) {
    let fg = if is_light() {
        Color32::from_rgb(55, 65, 81)
    } else {
        Color32::from_rgb(220, 224, 230)
    };
    egui::Frame::new()
        .fill(bg_keycap())
        .corner_radius(CornerRadius::same(4))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(label).size(10.5).color(fg));
        });
}

/// 渲染圆角胶囊按钮
pub fn pill_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let fill = if active { accent_bg() } else { bg_pill() };
    let text_color = if active && !is_light() {
        Color32::WHITE
    } else if active {
        accent()
    } else {
        text_primary()
    };
    let btn = egui::Button::new(egui::RichText::new(label).size(12.0).color(text_color))
        .fill(fill)
        .corner_radius(CornerRadius::same(6))
        .stroke(if active {
            Stroke::new(1.0_f32, accent())
        } else {
            Stroke::new(1.0_f32, border_subtle())
        });
    ui.add(btn)
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 统一将所有悬浮提示显示在鼠标上方，避免被鼠标指针遮挡
pub trait HoverTipExt {
    fn on_hover_tip(self, text: impl Into<String>) -> Self;
}

impl HoverTipExt for egui::Response {
    fn on_hover_tip(self, text: impl Into<String>) -> Self {
        if self.hovered() {
            let text = text.into();
            if !text.is_empty() {
                if let Some(pos) = self.ctx.input(|i| i.pointer.hover_pos()) {
                    let screen = self.ctx.screen_rect();
                    let near_top = pos.y - 38.0 < screen.top();
                    let (tip_pos, pivot) = if near_top {
                        (
                            egui::pos2(
                                pos.x.clamp(
                                    screen.left() + 60.0,
                                    (screen.right() - 60.0).max(screen.left() + 60.0),
                                ),
                                (pos.y + 18.0).min(screen.bottom() - 20.0),
                            ),
                            egui::Align2::CENTER_TOP,
                        )
                    } else {
                        (
                            egui::pos2(
                                pos.x.clamp(
                                    screen.left() + 60.0,
                                    (screen.right() - 60.0).max(screen.left() + 60.0),
                                ),
                                (pos.y - 12.0).max(screen.top() + 2.0),
                            ),
                            egui::Align2::CENTER_BOTTOM,
                        )
                    };
                    egui::Area::new(self.id.with("rupic_hover_tip"))
                        .fixed_pos(tip_pos)
                        .pivot(pivot)
                        .order(egui::Order::Tooltip)
                        .fade_in(false)
                        .interactable(false)
                        .show(&self.ctx, |ui| {
                            egui::Frame::new()
                                .fill(bg_surface())
                                .corner_radius(CornerRadius::same(6))
                                .stroke(Stroke::new(1.0_f32, border_subtle()))
                                .inner_margin(Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(text)
                                            .size(11.5)
                                            .color(text_primary()),
                                    );
                                });
                        });
                }
            }
        }
        self
    }
}
