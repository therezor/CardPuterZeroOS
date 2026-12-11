//! Per-user data shared by Settings and the SDK's Pinyin input.

use std::path::{Path, PathBuf};

pub const HISTORY_DIR: &str = ".local/state/gh0st/pinyin-history";

pub fn history(home: &Path) -> PathBuf {
    home.join(HISTORY_DIR).join("choices.tsv")
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/nonexistent"))
}
