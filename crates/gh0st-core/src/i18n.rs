//! Display language, independent of the OS locale and filesystem names.

use self::catalog::Section;
use crate::config::{Config, key};
use std::cell::Cell;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    SimplifiedChinese,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::SimplifiedChinese];

    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "en" => Some(Self::English),
            "zh-CN" => Some(Self::SimplifiedChinese),
            _ => None,
        }
    }

    pub fn of(config: &Config) -> Self {
        config
            .get_str(key::LANGUAGE)
            .and_then(Self::from_code)
            .unwrap_or_default()
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::SimplifiedChinese => "zh-CN",
        }
    }

    pub fn name(self) -> &'static str {
        tr(match self {
            Self::English => "English",
            Self::SimplifiedChinese => "Simplified Chinese",
        })
    }

    /// Keep both choices readable even before a language pack has loaded.
    pub fn choice_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::SimplifiedChinese => "简体中文",
        }
    }
}

thread_local! {
    // The shell and each SDK app draw on their event-loop thread.
    static CURRENT: Cell<Language> = const { Cell::new(Language::English) };
}

pub fn language() -> Language {
    CURRENT.get()
}

pub fn set_language(language: Language) {
    CURRENT.set(language);
}

/// Translate system-owned UI text. Keep file names, input and other data raw.
pub fn tr(english: &str) -> &str {
    catalog::text(language(), Section::Ui, english).unwrap_or(english)
}

/// An error coming from a helper or OS call. Prefer a catalog entry, then
/// translate a recognized errno suffix while preserving any path or label.
pub fn diagnostic(text: &str) -> String {
    let translated = tr(text);
    if language() == Language::English || translated != text {
        return translated.into();
    }
    let Some((message, code)) = text
        .strip_suffix(')')
        .and_then(|value| value.rsplit_once(" (os error "))
    else {
        return text.into();
    };
    let Ok(code) = code.parse::<i32>() else {
        return text.into();
    };
    let error = std::io::Error::from_raw_os_error(code);
    let detail = errno_message(error.kind(), code);
    let original = error.to_string();
    if let Some(prefix) = text.strip_suffix(&original) {
        format!("{prefix}{detail}")
    } else if let Some((prefix, _)) = message.rsplit_once(": ") {
        format!("{prefix}: {detail}")
    } else {
        detail
    }
}

fn errno_message(kind: std::io::ErrorKind, code: i32) -> String {
    use std::io::ErrorKind::*;
    let key = match kind {
        NotFound => "No such file or directory",
        PermissionDenied => "Permission denied",
        ConnectionRefused => "Connection refused",
        ConnectionReset => "Connection reset",
        ConnectionAborted => "Connection aborted",
        HostUnreachable => "Host unreachable",
        NetworkUnreachable => "Network unreachable",
        NotConnected => "Not connected",
        AddrInUse => "Address already in use",
        AlreadyExists => "File already exists",
        BrokenPipe => "Broken pipe",
        WouldBlock => "Resource temporarily unavailable",
        IsADirectory => "Is a directory",
        NotADirectory => "Not a directory",
        DirectoryNotEmpty => "Directory not empty",
        ReadOnlyFilesystem => "Read-only file system",
        StorageFull => "No space left on device",
        InvalidInput => "Invalid input",
        InvalidData => "Invalid data",
        TimedOut => "Connection timed out",
        WriteZero => "Couldn't write",
        Interrupted => "Operation interrupted",
        Unsupported => "Operation not supported",
        UnexpectedEof => "Unexpected end of file",
        OutOfMemory => "Not enough memory",
        _ => return tr_arg("System error {code}", "{code}", code),
    };
    tr(key).into()
}

/// Insert data after translating a UI template, preserving the supplied value.
pub fn tr_arg(english: &str, marker: &str, value: impl std::fmt::Display) -> String {
    tr(english).replace(marker, &value.to_string())
}

/// Interpolate multiple fields without interpreting markers within a value.
pub fn tr_args(english: &str, args: &[(&str, &str)]) -> String {
    let mut text = tr(english);
    let mut result = String::with_capacity(text.len());
    while let Some(start) = text.find('{') {
        let Some(close) = text[start..].find('}') else {
            break;
        };
        let end = start + close + 1;
        let marker = &text[start..end];
        let value = args
            .iter()
            .find_map(|&(key, value)| (key == marker).then_some(value));
        result.push_str(&text[..start]);
        result.push_str(value.unwrap_or(marker));
        text = &text[end..];
    }
    result.push_str(text);
    result
}

pub fn of_total(done: impl std::fmt::Display, total: impl std::fmt::Display) -> String {
    tr_args(
        "{done} of {total}",
        &[
            ("{done}", &done.to_string()),
            ("{total}", &total.to_string()),
        ],
    )
}

pub fn territory_name<'a>(code: &str, english: &'a str) -> &'a str {
    match language() {
        Language::SimplifiedChinese => territory_chinese(code).unwrap_or(english),
        Language::English => {
            catalog::text(Language::English, Section::Territory, code).unwrap_or(english)
        }
    }
}

/// Used for search in either display language.
pub fn territory_chinese(code: &str) -> Option<&'static str> {
    catalog::lookup(Language::SimplifiedChinese, Section::Territory, code)
}

/// A zone's display name in summaries. The IANA ID remains the setting.
pub fn zone_name(zone: &str) -> &str {
    catalog::lookup(language(), Section::City, zone).unwrap_or(zone)
}

pub fn zone_city(zone: &str, fallback: &str) -> String {
    if let Some(name) = catalog::text(language(), Section::City, zone) {
        return name.into();
    }
    fallback.replace('_', " ")
}

/// Display names for the fixed English XDG directories directly below home.
pub fn directory_alias(home: &Path, path: &Path) -> Option<&'static str> {
    if path.parent()? != home {
        return None;
    }
    let name = path.file_name()?.to_str()?;
    if !matches!(
        name,
        "Desktop"
            | "Documents"
            | "Downloads"
            | "Music"
            | "Pictures"
            | "Public"
            | "Templates"
            | "Videos"
    ) {
        return None;
    }
    let label = catalog::text(language(), Section::Directory, name)?;
    (label != name).then_some(label)
}

pub(crate) fn app_name(file: &str) -> Option<&'static str> {
    catalog::lookup(language(), Section::AppName, file)
}

pub(crate) fn app_comment(file: &str) -> Option<&'static str> {
    catalog::lookup(language(), Section::AppComment, file)
}

mod catalog;
mod territory_pinyin;

pub use territory_pinyin::territory_pinyin;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_startup_labels_use_the_selected_language() {
        set_language(Language::SimplifiedChinese);
        assert_eq!(tr("Starting"), "正在启动");
        assert_eq!(tr("Starting…"), "正在启动…");
        assert_eq!(tr("Starting the desktop…"), "正在启动桌面…");
        set_language(Language::English);
        assert_eq!(tr("Starting"), "Starting");
        assert_eq!(tr("Starting…"), "Starting…");
    }

    #[test]
    fn english_is_default_and_unknown_text_is_unchanged() {
        set_language(Language::default());
        assert_eq!(Language::from_code("fr"), None);
        assert_eq!(tr("Settings"), "Settings");
        set_language(Language::SimplifiedChinese);
        assert_eq!(tr("Settings"), "设置");
        assert_eq!(tr("a user supplied value"), "a user supplied value");
        set_language(Language::English);
    }

    #[test]
    fn dynamic_messages_translate_the_template_and_preserve_literal_input() {
        set_language(Language::SimplifiedChinese);
        assert_eq!(
            tr_arg("No app matches “{query}”", "{query}", "Camera"),
            "未找到与「Camera」匹配的应用"
        );
        let args = [("{code}", "000123"), ("{name}", "Device {code}")];
        assert_eq!(
            tr_args("Type {code} on {name}, then Enter", &args),
            "在 Device {code} 上输入 000123，然后按回车。"
        );
        set_language(Language::English);
        assert_eq!(
            tr_args("Type {code} on {name}, then Enter", &args),
            "Type 000123 on Device {code}, then Enter"
        );
    }

    #[test]
    fn system_diagnostics_translate_errno_and_preserve_the_path() {
        let error = std::io::Error::from_raw_os_error(libc::EACCES);
        let message = format!("/mnt/My Card/Camera: {error}");
        set_language(Language::SimplifiedChinese);
        assert_eq!(diagnostic(&message), "/mnt/My Card/Camera: 权限不足");
        assert_eq!(diagnostic("device E0003"), "device E0003");
        set_language(Language::English);
        assert_eq!(diagnostic(&message), message);
    }

    #[test]
    fn aliases_apply_only_to_standard_directories_below_home() {
        let home = Path::new("/home/alex");
        set_language(Language::SimplifiedChinese);
        assert_eq!(directory_alias(home, &home.join("Downloads")), Some("下载"));
        assert_eq!(directory_alias(home, &home.join("work/Downloads")), None);
        assert_eq!(directory_alias(home, Path::new("/mnt/Downloads")), None);
        set_language(Language::English);
        assert_eq!(directory_alias(home, &home.join("Downloads")), None);
    }

    #[test]
    fn places_use_localized_labels_and_keep_an_english_fallback() {
        set_language(Language::SimplifiedChinese);
        assert_eq!(territory_name("CN", "China"), "中国");
        assert_eq!(territory_name("XX", "Unknown"), "Unknown");
        assert_eq!(zone_city("Europe/London", "London"), "伦敦");
        assert_eq!(zone_city("Example/Some_City", "Some_City"), "Some City");
        set_language(Language::English);
        assert_eq!(territory_name("CN", "China"), "China");
        assert_eq!(zone_city("Europe/London", "London"), "London");
    }
}
