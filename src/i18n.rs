//! 可扩展、编译期强校验的多语言系统（i18n）
//!
//! 扩展新语言时：只需在 `Language` 枚举与 `define_i18n!` 宏中新增一列，
//! 编译器会自动检查所有 `Tr` 键是否均已翻译，避免遗漏。

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    System,
    ZhCn,
    EnUs,
}

impl Default for Language {
    fn default() -> Self {
        Self::System
    }
}

static IS_ENGLISH: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "windows")]
fn system_is_chinese() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    (lang_id & 0x03FF) == 0x04
}

#[cfg(not(target_os = "windows"))]
fn system_is_chinese() -> bool {
    std::env::var("LANG")
        .map(|l| l.to_ascii_lowercase().starts_with("zh"))
        .unwrap_or(false)
}

pub fn set_language(lang: Language) {
    let english = match lang {
        Language::System => !system_is_chinese(),
        Language::ZhCn => false,
        Language::EnUs => true,
    };
    IS_ENGLISH.store(english, Ordering::Relaxed);
}

pub fn is_english() -> bool {
    IS_ENGLISH.load(Ordering::Relaxed)
}

/// 兼容旧调用与动态拼接文案的双语快捷函数
#[inline]
pub fn t<'a>(zh: &'a str, en: &'a str) -> &'a str {
    if is_english() {
        en
    } else {
        zh
    }
}

macro_rules! define_i18n {
    ( $( $key:ident => { zh: $zh:expr, en: $en:expr } ),* $(,)? ) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[allow(dead_code)]
        pub enum Tr {
            $( $key, )*
        }

        #[cfg(test)]
        pub const ALL_KEYS: &[Tr] = &[
            $( Tr::$key, )*
        ];

        #[inline]
        pub fn tr(key: Tr) -> &'static str {
            if is_english() {
                match key {
                    $( Tr::$key => $en, )*
                }
            } else {
                match key {
                    $( Tr::$key => $zh, )*
                }
            }
        }

        #[cfg(test)]
        pub fn tr_pair(key: Tr) -> (&'static str, &'static str) {
            match key {
                $( Tr::$key => ($zh, $en), )*
            }
        }
    };
}

define_i18n! {
    // 通用与导航
    Timeline => { zh: "时间线", en: "Timeline" },
    Folders => { zh: "文件夹", en: "Folders" },
    Layout => { zh: "布局", en: "Layout" },
    Sort => { zh: "排序", en: "Sort" },
    Grid => { zh: "网格", en: "Grid" },
    Masonry => { zh: "瀑布流", en: "Masonry" },
    BackToLibrary => { zh: "< 返回图库", en: "< Back" },
    Library => { zh: "图库", en: "Library" },
    Home => { zh: "主界面", en: "Home" },
    Settings => { zh: "设置", en: "Settings" },
    General => { zh: "常规", en: "General" },
    AiModels => { zh: "AI 模型接入", en: "AI Models" },
    Cancel => { zh: "取消", en: "Cancel" },
    Delete => { zh: "删除", en: "Delete" },
    Remove => { zh: "移除", en: "Remove" },
    Restore => { zh: "恢复", en: "Restore" },
    UnknownFile => { zh: "未知文件", en: "Unknown" },

    // 停靠位置
    DockTop => { zh: "上", en: "Top" },
    DockBottom => { zh: "下", en: "Bottom" },
    DockLeft => { zh: "左", en: "Left" },
    DockRight => { zh: "右", en: "Right" },
    DockSettings => { zh: "停靠设置...", en: "Dock settings..." },

    // 设置面板
    Appearance => { zh: "外观主题", en: "Theme" },
    FollowSystem => { zh: "跟随系统", en: "System" },
    ThemeLight => { zh: "浅色", en: "Light" },
    ThemeDark => { zh: "深色", en: "Dark" },
    AccentColor => { zh: "主题色", en: "Accent Color" },
    SystemAccent => { zh: "系统", en: "System" },
    FilmstripDockPos => { zh: "缩略图通览栏停靠位置", en: "Filmstrip Dock Position" },
    ViewerInteraction => { zh: "看图交互", en: "Viewer Interaction" },
    WheelSwitchImg => { zh: "鼠标滚轮切换上一张 / 下一张（按住 Ctrl + 滚轮缩放）", en: "Scroll wheel switches image (Ctrl+Wheel to zoom)" },
    EnableIcc => { zh: "启用 ICC 色彩管理（自动转换至 sRGB）", en: "Enable ICC color management (convert to sRGB)" },
    HiddenFolders => { zh: "已屏蔽的文件夹", en: "Hidden Folders" },
    NoHiddenFolders => { zh: "暂无已屏蔽的文件夹", en: "No hidden folders" },
    ExplorerContextMenu => { zh: "Windows 资源管理器右键菜单", en: "Windows Explorer Context Menu" },
    StatusLabel => { zh: "当前状态：", en: "Status: " },
    Registered => { zh: "已注册", en: "Registered" },
    NotRegistered => { zh: "未注册", en: "Not registered" },
    RegisterMenu => { zh: "注册右键菜单", en: "Register Menu" },
    UnregisterMenu => { zh: "卸载右键菜单", en: "Unregister Menu" },

    // 右键菜单
    OpenNewWindow => { zh: "在新窗口中打开", en: "Open in New Window" },
    CopyImage => { zh: "复制图片", en: "Copy Image" },
    CopyImagePath => { zh: "复制图片路径", en: "Copy Path" },
    RevealInExplorer => { zh: "在资源管理器中定位", en: "Reveal in Explorer" },
    DownloadCloud => { zh: "从云端下载此图片", en: "Download from Cloud" },
    SetWallpaper => { zh: "设为壁纸", en: "Set as Wallpaper" },
    Properties => { zh: "属性", en: "Properties" },
    DeleteToRecycle => { zh: "删除至回收站", en: "Move to Recycle Bin" },
    CallAiModel => { zh: "调用 AI 模型", en: "Run AI Model" },
    CallAiBatch => { zh: "调用 AI 批量处理", en: "Run AI Batch" },
    HideFolder => { zh: "屏蔽此文件夹", en: "Hide Folder" },

    // AI 窗口
    OcrMode => { zh: "OCR 模式", en: "OCR Mode" },
    ChatMode => { zh: "对话模式", en: "Chat Mode" },
    AiDockRight => { zh: "吸附右侧", en: "Dock Right" },
    UnloadModel => { zh: "释放模型占用", en: "Unload Model" },
    StartOcr => { zh: "开始识别", en: "Start OCR" },
    RerunOcr => { zh: "重新识别", en: "Re-run OCR" },
    CopyResult => { zh: "复制结果", en: "Copy" },
    Copied => { zh: "已复制", en: "Copied" },
    ExportMd => { zh: "导出 .md", en: "Export .md" },
    Send => { zh: "发送", en: "Send" },
    ClearChat => { zh: "清空对话", en: "Clear Chat" },
    NoImageSelected => { zh: "未选择图片", en: "No image selected" },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_i18n_all_keys_non_empty() {
        assert!(!ALL_KEYS.is_empty());
        for &k in ALL_KEYS {
            let (zh, en) = tr_pair(k);
            assert!(!zh.trim().is_empty(), "Missing zh for {:?}", k);
            assert!(!en.trim().is_empty(), "Missing en for {:?}", k);
        }
    }

    fn has_cjk(s: &str) -> bool {
        s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c))
    }

    #[test]
    fn test_no_unlocalized_cjk_in_ui() {
        let mut files = vec![std::path::PathBuf::from("src/app.rs")];
        if let Ok(entries) = std::fs::read_dir("src/ui") {
            for e in entries.filter_map(Result::ok) {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) == Some("rs") {
                    files.push(p);
                }
            }
        }
        files.sort();

        let mut violations = Vec::new();
        for path in files {
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            let code_part = content.split("#[cfg(test)]").next().unwrap_or(&content);
            let mut in_block_comment = false;
            let mut t_depth: i32 = 0;
            let mut en_branch_lines: i32 = 0;

            for (idx, line) in code_part.lines().enumerate() {
                let trimmed = line.trim_start();
                if in_block_comment {
                    if let Some(pos) = trimmed.find("*/") {
                        in_block_comment = false;
                        let _ = pos;
                    }
                    continue;
                }
                if trimmed.starts_with("/*") {
                    if !trimmed.contains("*/") {
                        in_block_comment = true;
                    }
                    continue;
                }
                if trimmed.starts_with("//") {
                    continue;
                }
                if trimmed.contains("is_english()") {
                    en_branch_lines = 10;
                    continue;
                }
                if en_branch_lines > 0 {
                    en_branch_lines -= 1;
                    continue;
                }

                let mut i = 0;
                let bytes = line.as_bytes();
                let mut line_violation = false;
                while i < bytes.len() {
                    if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                        break;
                    }
                    if line[i..].starts_with("i18n::t(") && t_depth == 0 {
                        t_depth = 1;
                        i += "i18n::t(".len();
                        continue;
                    }
                    if t_depth > 0 {
                        if bytes[i] == b'"' {
                            i += 1;
                            while i < bytes.len() {
                                if bytes[i] == b'\\' {
                                    i += 2;
                                    continue;
                                }
                                if bytes[i] == b'"' {
                                    i += 1;
                                    break;
                                }
                                i += 1;
                            }
                            continue;
                        }
                        if bytes[i] == b'(' {
                            t_depth += 1;
                        } else if bytes[i] == b')' {
                            t_depth -= 1;
                        }
                        i += 1;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        let start = i + 1;
                        i = start;
                        while i < bytes.len() {
                            if bytes[i] == b'\\' {
                                i += 2;
                                continue;
                            }
                            if bytes[i] == b'"' {
                                break;
                            }
                            i += 1;
                        }
                        if i <= bytes.len() {
                            let lit = &line[start..i];
                            if has_cjk(lit) && lit != "简体中文" {
                                line_violation = true;
                            }
                        }
                        i += 1;
                        continue;
                    }
                    i += 1;
                }
                if line_violation {
                    violations.push(format!("{}:{}: {}", path.display(), idx + 1, trimmed));
                }
            }
        }

        if !violations.is_empty() {
            panic!(
                "Found {} unlocalized CJK string literal(s) in UI:\n{}",
                violations.len(),
                violations.join("\n")
            );
        }
    }
}
