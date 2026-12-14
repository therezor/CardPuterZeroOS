//! Settings > Appearance > Home sort steps through home's sorts and saves
//! each in config.json, where the shell reads it.

use gh0st_app::testing::Driver;
use gh0st_core::apps::Sort;
use gh0st_core::config::Config;
use gh0st_settings::app::{Embed, Settings};
use gh0st_settings::model::PageId;

mod common;
use common::stub_tools;

#[test]
fn home_sort_steps_both_ways_and_is_saved() {
    stub_tools();
    let mut d = Driver::new(Settings::embedded(Embed {
        page: PageId::Appearance,
        label: "Settings".into(),
        skip: false,
        done: false,
    }));
    d.wait(1_000);
    let path = d.home().with_file_name("config.json");
    let sort = || Sort::of(&Config::load(&path));
    assert_eq!(sort(), Sort::Default);
    // Home sort is below Language and Home layout.
    d.keys("down\ndown\nright");
    assert_eq!(sort(), Sort::Name);
    d.keys("enter");
    assert_eq!(sort(), Sort::Installed);
    d.keys("right");
    assert_eq!(sort(), Sort::Default, "past the last comes the first");
    d.keys("left");
    assert_eq!(sort(), Sort::Installed);
}
