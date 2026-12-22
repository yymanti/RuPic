use std::sync::Arc;

use eframe::egui;

/// 加载 Windows 系统中文字体作为 fallback，避免中文界面与文件名显示方框
pub fn configure_fonts(ctx: &egui::Context) {
    let candidates = [
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
    ];

    let mut fonts = egui::FontDefinitions::default();

    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let font_name = "system_cjk".to_owned();
            fonts.font_data.insert(
                font_name.clone(),
                Arc::new(egui::FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push(font_name.clone());
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push(font_name);
            break;
        }
    }

    ctx.set_fonts(fonts);
}
