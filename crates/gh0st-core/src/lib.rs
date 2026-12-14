//! Everything below the pixels: config, apps, input, policies, the event
//! loop and child processes. The pure parts build and test on any host.

// Release builds abort on a panic, and here a panic takes the screen with it.
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

/// Gh0st OS's version, as the workspace sets it. The SDK keeps its own.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod apps;
pub mod backlight;
pub mod battery;
pub mod btmgmt;
pub mod child;
pub mod config;
pub mod debver;
pub mod desktop;
pub mod drives;
pub mod esc;
pub mod evdev;
pub mod fdpass;
pub mod handlers;
pub mod hid;
pub mod hidgadget;
pub mod hotspot;
pub mod i18n;
pub mod ident;
pub mod input_dir;
pub mod input_methods;
pub mod job;
pub mod json;
pub mod keyring;
pub mod keys;
pub mod line;
pub mod link;
pub mod media_keys;
pub mod mime;
pub mod nettools;
pub mod notify;
pub mod password;
pub mod pinyin;
pub mod player;
pub mod pointer;
pub mod procfs;
pub mod recent;
pub mod registry;
pub mod rfkill;
pub mod root;
pub mod rt;
pub mod sandbox;
pub mod script;
pub mod search;
pub mod sound;
pub mod status;
pub mod store;
pub mod sysconf;
pub mod trash;
pub mod uinput;
pub mod unsandboxed;
pub mod update;
pub mod uri;
pub mod usage;
