//! Per-user data shared by Settings and the SDK's Pinyin input.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::{ffi::OsString, fs};

pub const HISTORY_DIR: &str = ".local/state/gh0st/pinyin-history";
pub const SHELL_INPUT_SETTING: &str = "shell_input";
/// CPY1 clients use the Store name inside their sandbox. The system
/// endpoint has a separate host path so the Store engine keeps its name.
pub const STORE_ENGINE_HOST: &str = "gh0st-store-pinyin";
pub const STORE_ENGINE_CLIENT: &str = "cardputer-pinyin";
pub const TERMINAL_PINYIN: &str = "GH0ST_TERM_PINYIN";
const LVGL_STOCK_BRIDGE: &str = "/usr/lib/gh0st/libgh0st-lvgl-text-input.so";
const LVGL_STOCK_PROBE: &str = "/usr/libexec/gh0st-lvgl-probe";

/// Start a compatible native Store editor with the shared LVGL bridge.
pub fn lvgl_stock_command(app: &crate::apps::App) -> Option<Vec<OsString>> {
    if app.ours
        || app.entry.terminal
        || app.entry.sdk.is_some()
        || !Path::new(LVGL_STOCK_BRIDGE).is_file()
    {
        return None;
    }
    // Shell expansion and desktop field codes still go through the
    // stock launcher. A simple command can run its executable directly.
    let mut args = app.entry.exec.split_ascii_whitespace();
    let exe = args.next()?;
    if !app
        .entry
        .exec
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b" /_-.+:=,".contains(&b))
    {
        return None;
    }
    let exe_path = Path::new(exe);
    if !exe_path.is_absolute() {
        return None;
    }
    let file = fs::metadata(exe_path).ok()?;
    if !file.is_file() || file.uid() != 0 || file.mode() & 0o022 != 0 {
        return None;
    }
    if !std::process::Command::new(LVGL_STOCK_PROBE)
        .arg(exe)
        .status()
        .ok()
        .is_some_and(|status| status.success())
    {
        return None;
    }
    let mut command = vec![
        "/usr/bin/env".into(),
        format!("LD_PRELOAD={LVGL_STOCK_BRIDGE}").into(),
        "GH0ST_LVGL_TEXT_INPUT=1".into(),
    ];
    command.push(exe.into());
    command.extend(args.map(OsString::from));
    Some(command)
}

/// The Shell composes text for a compatible editor without preloading a
/// third-party bridge. An explicit per-app choice still wins.
pub fn shell_input_enabled(config: &crate::config::Config, file: &str) -> bool {
    config
        .get_bool(&crate::apps::app_key(file, SHELL_INPUT_SETTING))
        .unwrap_or(true)
}

pub fn history(home: &Path) -> PathBuf {
    home.join(HISTORY_DIR).join("choices.tsv")
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/nonexistent"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{apps, config::Config};

    #[test]
    fn a_compatible_editor_defaults_on_and_keeps_an_explicit_choice() {
        let path = std::env::temp_dir()
            .join(format!("gh0st-shell-pinyin-{}", std::process::id()))
            .join("config.json");
        let mut config = Config::load(&path);
        let file = "an-editor.desktop";
        let input = apps::app_key(file, "input");
        let shell_input = apps::app_key(file, SHELL_INPUT_SETTING);
        assert!(shell_input_enabled(&config, file));
        assert_eq!(config.get_bool(&input), None);

        config.set_bool(&input, false);
        assert!(shell_input_enabled(&config, file));
        config.set_bool(&shell_input, false);
        assert!(!shell_input_enabled(&config, file));
        config.set_bool(&shell_input, true);
        assert!(shell_input_enabled(&config, file));
        assert_eq!(config.get_bool(&input), Some(false));
    }
}
