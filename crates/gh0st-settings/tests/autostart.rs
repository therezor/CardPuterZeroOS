//! Settings > Apps > an app > Start automatically: only a background app
//! shows the switch, and it saves the key the shell reads.

use gh0st_app::testing::Driver;
use gh0st_core::apps;
use gh0st_core::config::Config;
use gh0st_settings::app::{Embed, Settings};
use gh0st_settings::model::PageId;

mod common;
use common::stub_tools;

#[test]
fn start_automatically_is_saved_and_only_shown_for_a_background_app() {
    stub_tools();
    let dir = std::env::temp_dir().join(format!("gh0st-settings-autostart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for sub in ["ours", "stock", "icons"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    std::fs::write(
        dir.join("ours/sync.desktop"),
        "[Desktop Entry]\nType=Application\nName=Sync\nExec=/bin/sh -c sync\n",
    )
    .unwrap();
    // SAFETY: this test binary runs this one test, before any thread reads
    // the environment.
    unsafe {
        std::env::set_var("GH0ST_APPS_OURS", dir.join("ours"));
        std::env::set_var("GH0ST_APPS_STOCK", dir.join("stock"));
        std::env::set_var("GH0ST_ICON_ROOT", dir.join("icons"));
    }
    let mut d = Driver::new(Settings::embedded(Embed {
        page: PageId::App("sync.desktop".into()),
        label: "Apps".into(),
        skip: false,
        done: false,
    }));
    d.wait(5_000);
    let path = d.home().with_file_name("config.json");
    let config = || Config::load(&path);
    assert!(!apps::autostart(&config(), "sync.desktop", false, false));
    // Show on home, Icon, Run in background.
    d.keys("down\ndown\nenter");
    assert!(apps::runs_behind(&config(), "sync.desktop", false));
    // The switch appears next, under Run in background.
    d.keys("down\nenter");
    assert!(config().get_bool(&apps::autostart_key("sync.desktop")) == Some(true));
    assert!(apps::autostart(&config(), "sync.desktop", false, false));
    // Turning background off turns autostart off with it.
    d.keys("up\nenter");
    assert!(!apps::runs_behind(&config(), "sync.desktop", false));
    assert!(!apps::autostart(&config(), "sync.desktop", true, true));
    let _ = std::fs::remove_dir_all(&dir);
}
