//! 中英文双语本地化支持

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
    // Primary language ID 0x04 = LANG_CHINESE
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

/// 根据当前界面语言返回中文或英文文案
#[inline]
pub fn t<'a>(zh: &'a str, en: &'a str) -> &'a str {
    if is_english() {
        en
    } else {
        zh
    }
}
