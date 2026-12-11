//! Input methods are offered independently of the display language.

use crate::config::{self, Config};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputLanguage {
    SimplifiedChinese,
}

impl InputLanguage {
    pub fn label(self) -> &'static str {
        match self {
            Self::SimplifiedChinese => "Simplified Chinese",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputMethod {
    ChinesePinyin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputMethodState {
    Available,
    Disabled,
    Enabled,
}

impl InputMethod {
    pub const ALL: [Self; 1] = [Self::ChinesePinyin];

    pub fn label(self) -> &'static str {
        match self {
            Self::ChinesePinyin => "Chinese (Pinyin)",
        }
    }

    pub fn language(self) -> InputLanguage {
        match self {
            Self::ChinesePinyin => InputLanguage::SimplifiedChinese,
        }
    }

    pub fn config_key(self) -> &'static str {
        match self {
            Self::ChinesePinyin => config::key::PINYIN_ENABLED,
        }
    }

    pub fn default_state(self) -> InputMethodState {
        match self {
            // Earlier versions always offered Pinyin on Ctrl+Space.
            Self::ChinesePinyin => InputMethodState::Enabled,
        }
    }

    pub fn state(self, config: &Config) -> InputMethodState {
        match config.get_bool(self.config_key()) {
            Some(true) => InputMethodState::Enabled,
            Some(false) => InputMethodState::Disabled,
            None => self.default_state(),
        }
    }

    pub fn enabled(self, config: &Config) -> bool {
        self.state(config) == InputMethodState::Enabled
    }
}
