use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Locale {
    En = 0,
    ZhCn = 1,
}

impl Locale {
    pub fn parse(tag: &str) -> Self {
        let trimmed = tag.trim();
        if trimmed.len() >= 2 && trimmed.as_bytes()[..2].eq_ignore_ascii_case(b"zh") {
            Self::ZhCn
        } else {
            Self::En
        }
    }

    pub fn detect_from_vars<'a>(vars: impl IntoIterator<Item = Option<&'a str>>) -> Self {
        for raw in vars {
            let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            if val.eq_ignore_ascii_case("C")
                || val.eq_ignore_ascii_case("POSIX")
                || val.starts_with("C.")
                || val.starts_with("POSIX.")
            {
                continue;
            }
            return Self::parse(val);
        }
        Self::En
    }

    pub fn detect_system() -> Self {
        let lc_all = std::env::var("LC_ALL").ok();
        let lc_messages = std::env::var("LC_MESSAGES").ok();
        let lang = std::env::var("LANG").ok();
        Self::detect_from_vars([lc_all.as_deref(), lc_messages.as_deref(), lang.as_deref()])
    }

    pub fn tray_show(self) -> &'static str {
        match self {
            Self::En => "Show Window",
            Self::ZhCn => "显示主窗口",
        }
    }

    pub fn tray_quit(self) -> &'static str {
        match self {
            Self::En => "Quit",
            Self::ZhCn => "退出",
        }
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn tray_description(self) -> &'static str {
        match self {
            Self::En => "Offline MDict (.mdx/.mdd) dictionary viewer",
            Self::ZhCn => "离线 MDict（.mdx / .mdd）词典阅读器",
        }
    }

    pub fn err_register_hotkey(self, shortcut: &str, err: impl Display) -> String {
        match self {
            Self::En => format!("Failed to register global shortcut '{shortcut}': {err}"),
            Self::ZhCn => format!("注册全局快捷键 '{shortcut}' 失败: {err}"),
        }
    }

    pub fn err_corrupt_config(self, err: impl Display) -> String {
        match self {
            Self::En => format!("Corrupt config file (backed up to lexilo.json.bak): {err}"),
            Self::ZhCn => format!("配置文件格式损坏（已备份至 lexilo.json.bak）：{err}"),
        }
    }
}

pub struct LocaleState(AtomicU8);

impl LocaleState {
    pub fn new(locale: Locale) -> Self {
        Self(AtomicU8::new(locale as u8))
    }

    pub fn get(&self) -> Locale {
        match self.0.load(Ordering::Relaxed) {
            1 => Locale::ZhCn,
            _ => Locale::En,
        }
    }

    pub fn set(&self, locale: Locale) -> bool {
        let prev = self.0.swap(locale as u8, Ordering::Relaxed);
        prev != locale as u8
    }
}

#[cfg(test)]
mod tests {
    use super::Locale;

    #[test]
    fn parse_recognizes_chinese_and_defaults_to_english() {
        assert_eq!(Locale::parse("zh-CN"), Locale::ZhCn);
        assert_eq!(Locale::parse("zh_CN.UTF-8"), Locale::ZhCn);
        assert_eq!(Locale::parse("ZH-Hans"), Locale::ZhCn);
        assert_eq!(Locale::parse("en-US"), Locale::En);
        assert_eq!(Locale::parse("fr_FR.UTF-8"), Locale::En);
        assert_eq!(Locale::parse(""), Locale::En);
    }

    #[test]
    fn detect_from_vars_skips_empty_and_posix_fallbacks() {
        assert_eq!(
            Locale::detect_from_vars([None, Some(""), Some("C.UTF-8"), Some("zh_CN.UTF-8")]),
            Locale::ZhCn
        );
        assert_eq!(
            Locale::detect_from_vars([Some("POSIX"), Some("en_US.UTF-8"), Some("zh_CN.UTF-8")]),
            Locale::En
        );
        assert_eq!(Locale::detect_from_vars([None, Some("C")]), Locale::En);
    }

    #[test]
    fn messages_include_expected_content() {
        assert_eq!(Locale::En.tray_show(), "Show Window");
        assert_eq!(Locale::ZhCn.tray_show(), "显示主窗口");
        assert_eq!(Locale::En.tray_quit(), "Quit");
        assert_eq!(Locale::ZhCn.tray_quit(), "退出");
        assert!(Locale::En.err_register_hotkey("Alt+Space", "busy").contains("Alt+Space"));
        assert!(Locale::ZhCn.err_register_hotkey("Alt+Space", "busy").contains("Alt+Space"));
        assert!(Locale::En.err_corrupt_config("eof").contains("lexilo.json.bak"));
        assert!(Locale::ZhCn.err_corrupt_config("eof").contains("lexilo.json.bak"));
    }
}
