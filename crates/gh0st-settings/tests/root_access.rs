//! Settings > Apps > an app > Root access: on shows the warning first and
//! only its yes runs the helper. A logging pkexec stands in for the
//! helper, which here writes no list, so the switch reads off again.

use std::os::unix::fs::PermissionsExt;

use gh0st_app::testing::Driver;
use gh0st_settings::app::{Embed, ROOT_TITLE, Settings};
use gh0st_settings::model::PageId;

mod common;
use common::stub_tools;

#[test]
fn the_warning_comes_before_root_and_only_its_yes_gives_it() {
    stub_tools();
    let dir = std::env::temp_dir().join(format!("gh0st-settings-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for sub in ["ours", "stock", "bin"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    std::fs::write(
        dir.join("stock/zero-net-mon.desktop"),
        "[Desktop Entry]\nType=Application\nName=Zero Net Mon\nExec=/bin/sh -c x\n",
    )
    .unwrap();
    let log = dir.join("log");
    let pkexec = dir.join("bin/pkexec");
    std::fs::write(
        &pkexec,
        format!("#!/bin/sh\necho \"$*\" >> {}\nexit 0\n", log.display()),
    )
    .unwrap();
    std::fs::set_permissions(&pkexec, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        dir.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    // SAFETY: this test binary runs this one test, before any thread reads
    // the environment.
    unsafe {
        std::env::set_var("PATH", path);
        std::env::set_var("GH0ST_APPS_OURS", dir.join("ours"));
        std::env::set_var("GH0ST_APPS_STOCK", dir.join("stock"));
        std::env::set_var("GH0ST_ICON_ROOT", dir.join("icons"));
    }
    let mut d = Driver::new(Settings::embedded(Embed {
        page: PageId::App("zero-net-mon.desktop".into()),
        label: "Apps".into(),
        skip: false,
        done: false,
    }));
    d.wait(5_000);
    let ran = || std::fs::read_to_string(&log).unwrap_or_default();
    // Root access is the page's last row.
    d.keys(&"down\n".repeat(30));
    d.keys("enter");
    assert_eq!(d.dialog().map(|(t, _)| t), Some(ROOT_TITLE), "the warning");
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    d.keys("esc").jobs(2_000);
    assert_eq!(d.dialog(), None);
    assert!(!ran().contains("root"), "cancel runs nothing");
    d.keys("enter");
    assert_eq!(d.dialog().map(|(t, _)| t), Some(ROOT_TITLE));
    d.keys("enter").jobs(2_000);
    assert!(
        ran().contains("gh0st-helper root zero-net-mon on"),
        "{}",
        ran()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
