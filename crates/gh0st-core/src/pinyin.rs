//! Per-user data shared by Settings and the SDK's Pinyin input.

use std::path::{Path, PathBuf};

pub const HISTORY_DIR: &str = ".local/state/gh0st/pinyin-history";
pub const SHELL_INPUT_SETTING: &str = "shell_input";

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
