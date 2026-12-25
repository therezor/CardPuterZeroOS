//! The page over the fake helper: a file given on the command line opens,
//! the arrows move through its folder, and nothing wakes while it rests.

use gh0st_app::testing::Driver;
use gh0st_media::app::Media;
use gh0st_media::helper::Source;
use std::path::PathBuf;

fn home(name: &str) -> PathBuf {
    let h = std::env::temp_dir().join(format!("gh0st-media-flow-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&h);
    std::fs::create_dir_all(h.join("Pictures")).unwrap();
    for n in ["a.jpg", "b.png", "c.heic", "d.mp4", "notes.txt"] {
        std::fs::write(h.join("Pictures").join(n), b"x").unwrap();
    }
    h
}

#[test]
fn a_file_given_opens_on_the_whole_screen() {
    let h = home("given");
    // The panel: a 4:3 screen has no black beside a 4:3 photo.
    let page = Media::with(Source::Fake, h.clone(), Some(h.join("Pictures/b.png")));
    let mut d = Driver::sized(page, 320, 170);
    d.pump(300);
    // A whole-screen picture covers the top bar's rows: a 4:3 photo is
    // as tall as the screen, black either side.
    let f = d.frame();
    assert!(
        (140..180).all(|x| f.get(x, 2) != 0),
        "the picture reaches the top"
    );
    assert!((0..40).all(|x| f.get(x, 85) == 0), "black beside it");
    assert!(d.toast().is_none());
}

#[test]
fn nothing_wakes_while_a_picture_rests() {
    let h = home("idle");
    let mut d = Driver::new(Media::with(
        Source::Fake,
        h.clone(),
        Some(h.join("Pictures/a.jpg")),
    ));
    d.pump(300);
    d.frame();
    // The first frame, then the clock's minute, and nothing else.
    assert!(d.idle_wakes(600_000) <= 11);
}

#[test]
fn a_missing_helper_says_so_and_the_places_still_list() {
    let h = home("missing");
    let mut d = Driver::new(Media::with(Source::Missing, h, None));
    d.pump(50);
    d.frame();
    d.keys("x\nenter").pump(50);
    d.frame();
    assert!(!d.quit());
}

#[test]
fn esc_on_a_file_another_app_opened_goes_back_to_that_app() {
    let h = home("back");
    let mut d = Driver::new(Media::with(
        Source::Fake,
        h.clone(),
        Some(h.join("Pictures/a.jpg")),
    ));
    d.pump(300);
    d.keys("esc");
    assert!(d.quit(), "Esc leaves for the app that opened the file");

    // Browsed to by hand, the same picture goes back to its folder.
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.keys("x\nenter");
    d.pump(300);
    d.keys("enter");
    d.pump(300);
    d.keys("esc");
    assert!(!d.quit());
}

#[test]
fn leaving_a_song_another_app_opened_keeps_it_playing() {
    let h = home("song");
    std::fs::create_dir_all(h.join("Music")).unwrap();
    std::fs::write(h.join("Music/song.mp3"), b"x").unwrap();
    let mut d = Driver::new(Media::with(
        Source::Fake,
        h.clone(),
        Some(h.join("Music/song.mp3")),
    ));
    d.pump(300);
    d.keys("esc");
    assert!(d.left(), "steps back to the opener instead of closing");
}

fn songs(name: &str) -> PathBuf {
    let h = home(name);
    for d in [
        "Music/Album",
        "Music/Other",
        "Pictures/DCIM/Camera",
        "Videos",
    ] {
        std::fs::create_dir_all(h.join(d)).unwrap();
    }
    for f in [
        "Music/Album/1.mp3",
        "Music/Album/2.mp3",
        "Music/Other/x.mp3",
    ] {
        std::fs::write(h.join(f), b"x").unwrap();
    }
    h
}

/// Each key, then time and a frame, as on the device: a list learns its
/// rows when drawn.
fn step(d: &mut Driver, keys: &str) {
    for k in keys.lines() {
        d.keys(k);
        d.pump(300);
        d.frame();
    }
}

#[test]
fn music_plays_on_through_other_folders() {
    let h = songs("folders");
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    // Music place, Album, the first song.
    step(&mut d, "x\nx\nx\nenter\nenter\nenter");
    assert_eq!(d.status(), None, "on its own page, no word");
    step(&mut d, "esc");
    assert_eq!(d.status().as_deref(), Some("Playing"), "behind the grid");
    step(&mut d, "esc");
    assert_eq!(d.status().as_deref(), Some("Playing"), "in another folder");
}

#[test]
fn behind_another_app_the_music_has_a_notice_with_pause_and_next() {
    let h = songs("notice");
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    step(&mut d, "x\nx\nx\nenter\nenter\nenter");
    assert!(d.notices().is_empty(), "none while in front");
    d.pause().pump(100);
    let n = d.notices();
    assert_eq!(n.len(), 1);
    let ids: Vec<&str> = n[0].actions.iter().map(|(i, _)| i.as_str()).collect();
    assert_eq!(ids, ["pause", "next"]);
    d.notice_action("playing", "pause").pump(100);
    assert_eq!(
        d.notices()[0].actions[0].0,
        "play",
        "the chip turns to Play"
    );
    let title = d.notices()[0].title.clone();
    d.notice_action("playing", "next").pump(300);
    assert_ne!(d.notices()[0].title, title, "the next song");
    d.resume().pump(100);
    assert!(d.notices().is_empty(), "gone in front");
}

#[test]
fn low_memory_keeps_the_picture_on_screen() {
    let h = home("lowmem");
    let mut d = Driver::new(Media::with(
        Source::Fake,
        h.clone(),
        Some(h.join("Pictures/a.jpg")),
    ));
    d.pump(300);
    let before = d.frame().pixels().to_vec();
    d.low_memory(255).pump(300);
    assert_eq!(d.frame().pixels(), &before[..]);
}

#[test]
fn the_chooser_opens_a_folder_or_a_file_and_nothing_picked_changes_nothing() {
    let h = songs("pick");
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    // The start page's last row: Other folder.
    step(&mut d, "x\nx\nx\nx\nx\nenter");
    let asked = d.picks();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].mode, gh0st_app::PickMode::Folder);
    d.answer_pick(Some(vec![h.join("Music/Album")]));
    d.frame();
    assert_eq!(d.title(), "Album");

    // The menu's Open file, from the grid: several types, several files.
    step(&mut d, "o");
    let asked = d.picks();
    assert_eq!(asked[0].mode, gh0st_app::PickMode::Open);
    assert!(asked[0].multiple);
    assert_eq!(asked[0].filters.len(), 4);
    assert_eq!(
        asked[0].folder.as_deref(),
        Some(h.join("Music/Album").as_path())
    );
    d.answer_pick(None);
    assert_eq!(d.title(), "Album", "nothing picked, nothing changes");
    step(&mut d, "o");
    d.answer_pick(Some(vec![h.join("Pictures/b.png")]));
    d.pump(300);
    step(&mut d, "esc");
    assert!(
        !d.quit() && !d.left(),
        "picked here: Esc goes back to the folder"
    );
    assert_eq!(d.title(), "Pictures");
}

#[test]
fn a_long_clip_goes_on_from_where_it_stopped() {
    let h = home("resume");
    std::fs::create_dir_all(h.join("Videos")).unwrap();
    std::fs::write(h.join("Videos/movie night.mkv"), b"x").unwrap();
    let film = h.join("Videos/movie night.mkv");
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), Some(film.clone())));
    d.pump(300);
    d.frame();
    // Play, then 30 s on; leaving keeps the place.
    step(&mut d, "enter\n7\n7\n7");
    step(&mut d, "esc");
    assert!(d.quit());
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), Some(film)));
    d.pump(300);
    d.frame();
    step(&mut d, "enter");
    assert!(
        d.toast().is_some_and(|t| t.starts_with("From 00:3")),
        "{:?}",
        d.toast()
    );
}

#[test]
fn the_grid_and_a_paused_video_rest_and_a_slideshow_keeps_awake_only_while_it_runs() {
    let h = home("rest");
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    step(&mut d, "x\nenter");
    d.pump(1000);
    assert!(d.idle_wakes(600_000) <= 11, "the grid");
    step(&mut d, "p");
    assert!(d.awake(), "a slideshow keeps the screen on");
    step(&mut d, "p");
    assert!(!d.awake(), "and lets it go");
    step(&mut d, "esc");
    // The video, played and paused.
    let mut d = Driver::new(Media::with(
        Source::Fake,
        h.clone(),
        Some(h.join("Pictures/d.mp4")),
    ));
    d.pump(300);
    d.frame();
    step(&mut d, "enter");
    d.pump(1000);
    step(&mut d, "enter");
    d.pump(1000);
    assert!(!d.awake(), "paused, the screen may go dark");
    assert!(d.idle_wakes(600_000) <= 11, "a paused video");
}

#[test]
fn the_helper_lets_go_of_a_picture_once_nothing_shows_it() {
    use gh0st_media::fake::forgotten;
    use std::time::{Duration, SystemTime};
    let h = home("forget");
    let trip = h.join("Pictures/Trip");
    std::fs::create_dir_all(&trip).unwrap();
    // Newest first: the clip, then the photo.
    for (n, age) in [("x.jpg", 60), ("y.mp4", 0)] {
        let f = std::fs::File::create(trip.join(n)).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(age))
            .unwrap();
    }
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    step(&mut d, "o");
    d.answer_pick(Some(vec![trip.join("x.jpg")]));
    d.pump(300);
    d.frame();
    assert_eq!(forgotten(&trip), 0, "the photo shows");
    step(&mut d, "left");
    assert_eq!(forgotten(&trip), 1, "the clip took the screen");
    step(&mut d, "esc");
    let before = forgotten(&trip);
    step(&mut d, "right\nenter");
    step(&mut d, "esc");
    assert_eq!(forgotten(&trip), before + 1, "back to the grid");
}

/// Seeks `song` to its end and presses `then` with the last keys: the end
/// is heard after it. A key at a time to 25 s short, so the link keeps up,
/// then 60 s at once, for a helper slow to say where it is.
fn to_the_end(d: &mut Driver, song: &std::path::Path, then: &str) {
    let dur = gh0st_media::fake::info_of(&song.to_string_lossy())
        .unwrap()
        .dur_ms;
    for _ in 0..(dur - 25_000) / 10_000 {
        d.keys("f").pump(30);
    }
    d.keys(&format!("f\nf\nf\nf\nf\nf{then}"));
    d.pump(500);
}

#[test]
fn behind_the_grid_the_next_song_is_the_one_named() {
    let h = songs("handover");
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    step(&mut d, "x\nx\nx\nenter\nenter\nenter");
    // The song ends while the grid shows its tile: the next one plays.
    to_the_end(&mut d, &h.join("Music/Album/1.mp3"), "\nesc");
    assert_eq!(d.status().as_deref(), Some("Playing"));
    d.pause().pump(300);
    assert_eq!(d.notices()[0].title, "2", "not the tile selected");
}

#[test]
fn a_song_that_cant_open_is_passed_over_for_the_one_after() {
    let h = songs("passover");
    std::fs::write(h.join("Music/Album/1z broken.mp3"), b"x").unwrap();
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    step(&mut d, "x\nx\nx\nenter\nenter\nenter");
    to_the_end(&mut d, &h.join("Music/Album/1.mp3"), "\nesc");
    assert_eq!(d.status().as_deref(), Some("Playing"));
    d.pause().pump(300);
    assert_eq!(d.notices()[0].title, "2", "the broken one is passed over");
}

#[test]
fn repeat_turned_off_on_the_last_song_ends_the_music_there() {
    let h = songs("repeat");
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    // The album's last song, repeat on and off again.
    step(&mut d, "x\nx\nx\nenter\nenter\nright\nenter\nr\nr");
    to_the_end(&mut d, &h.join("Music/Album/2.mp3"), "");
    d.pause().pump(300);
    assert!(d.notices().is_empty(), "nothing plays on");
    d.resume().pump(100);
    // Play again: the queue, as music.
    step(&mut d, "enter\nesc");
    assert_eq!(d.status().as_deref(), Some("Playing"));
}

#[test]
fn a_song_that_cant_play_leaves_no_word_that_it_plays() {
    let h = songs("playerr");
    std::fs::write(h.join("Music/Album/0 broken.mp3"), b"x").unwrap();
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    step(&mut d, "x\nx\nx\nenter\nenter\nenter");
    assert!(d.toast().is_some_and(|t| t.starts_with("Can't play")));
    step(&mut d, "esc");
    assert_eq!(d.status(), None);
}

#[test]
fn under_music_the_arrows_still_step_through_pictures() {
    let h = songs("arrows");
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    step(&mut d, "x\nx\nx\nenter\nenter\nenter\no");
    d.answer_pick(Some(vec![h.join("Pictures/a.jpg")]));
    d.pump(300);
    let before = d.frame().pixels().to_vec();
    step(&mut d, "right");
    assert!(d.frame().pixels() != &before[..], "the next picture");
    assert_eq!(d.status().as_deref(), Some("Playing"));
}

#[test]
fn a_moving_picture_moves_and_the_arrows_pass_it() {
    use std::time::{Duration, SystemTime};
    let h = home("anim");
    let dir = h.join("Pictures/Anim");
    std::fs::create_dir_all(&dir).unwrap();
    // Newest first: the moving one, then a still one.
    for (n, age) in [("lights.gif", 0), ("still.jpg", 60)] {
        let f = std::fs::File::create(dir.join(n)).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(age))
            .unwrap();
    }
    let mut d = Driver::new(Media::with(
        Source::Fake,
        h.clone(),
        Some(dir.join("lights.gif")),
    ));
    d.pump(300);
    let a = d.frame().pixels().to_vec();
    d.pump(300);
    assert!(d.frame().pixels() != &a[..], "it moves");
    assert!(!d.awake(), "a picture doesn't hold the screen on");
    step(&mut d, "right");
    let b = d.frame().pixels().to_vec();
    d.pump(300);
    assert!(d.frame().pixels() == &b[..], "the next one is still");
}

#[test]
fn a_file_the_folder_hides_opens_all_the_same() {
    let h = home("hidden");
    std::fs::write(h.join("Pictures/.secret.jpg"), b"x").unwrap();
    let mut d = Driver::new(Media::with(
        Source::Fake,
        h.clone(),
        Some(h.join("Pictures/./.secret.jpg")),
    ));
    d.pump(300);
    let f = d.frame();
    assert!((140..180).all(|x| f.get(x, 2) != 0), "on the whole screen");
    assert!(d.toast().is_none());
}

#[test]
fn a_slideshow_starts_at_a_picture_and_ends_with_its_folder() {
    let h = home("slides");
    std::fs::create_dir_all(h.join("Pictures/Trip")).unwrap();
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    // The first tile is the folder: the show starts at the picture after.
    step(&mut d, "x\nenter\np");
    assert_eq!(d.title(), "Media", "a picture, not the folder");
    assert!(d.awake());
    step(&mut d, "g");
    d.answer_pick(Some(vec![h.join("Pictures/Trip")]));
    d.frame();
    assert_eq!(d.title(), "Trip");
    assert!(!d.awake(), "the show ended");
}

#[test]
fn low_memory_keeps_the_tiles_on_screen() {
    let h = home("lowmem-grid");
    for i in 0..40 {
        std::fs::write(h.join(format!("Pictures/p{i:02}.jpg")), b"x").unwrap();
    }
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    step(&mut d, "x\nenter");
    // Down past the first screen and back, so tiles off screen were drawn.
    step(&mut d, "x\nx\nx\nx\nf\nf\nf\nf");
    d.pump(500);
    let before = d.frame().pixels().to_vec();
    d.low_memory(255).pump(300);
    assert!(d.frame().pixels() == &before[..]);
}

/// A folder of two pictures, `a` newer than `b`, and the grid on it with
/// `b` selected.
fn grid_on_b(name: &str) -> (Driver, PathBuf) {
    use std::time::{Duration, SystemTime};
    let h = home(name);
    let dir = h.join("Pictures/Pair");
    std::fs::create_dir_all(&dir).unwrap();
    for (n, age) in [("a.jpg", 60), ("b.png", 120)] {
        let f = std::fs::File::create(dir.join(n)).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(age))
            .unwrap();
    }
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    step(&mut d, "g");
    d.answer_pick(Some(vec![dir.clone()]));
    d.frame();
    step(&mut d, "right");
    (d, dir)
}

#[test]
fn back_in_front_the_grid_keeps_its_file_selected() {
    let (mut d, dir) = grid_on_b("relist");
    // A newer file comes first, as the camera's would.
    std::fs::write(dir.join("new.jpg"), b"x").unwrap();
    d.pump(100);
    d.pause().pump(100);
    d.resume().pump(100);
    d.frame();
    step(&mut d, "enter");
    assert_eq!(d.recent().first(), Some(&dir.join("b.png")));
    step(&mut d, "esc\nleft\nleft\nenter");
    assert_eq!(d.recent().first(), Some(&dir.join("new.jpg")));
}

#[cfg(target_os = "linux")]
#[test]
fn the_grid_follows_its_folder_as_it_changes() {
    let (mut d, dir) = grid_on_b("watch");
    std::fs::write(dir.join("new.jpg"), b"x").unwrap();
    d.pump(100);
    d.wait(400);
    d.frame();
    step(&mut d, "left\nleft\nenter");
    assert_eq!(d.recent().first(), Some(&dir.join("new.jpg")));
}

#[test]
fn a_video_left_behind_keeps_its_place() {
    let h = home("left");
    std::fs::create_dir_all(h.join("Videos")).unwrap();
    std::fs::write(h.join("Videos/movie night.mkv"), b"x").unwrap();
    let film = h.join("Videos/movie night.mkv");
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), Some(film.clone())));
    d.pump(300);
    d.frame();
    step(&mut d, "enter\n7\n7\n7");
    // Another app comes in front, and this one never comes back.
    d.pause().pump(100);
    drop(d);
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), Some(film)));
    d.pump(300);
    d.frame();
    step(&mut d, "enter");
    assert!(
        d.toast().is_some_and(|t| t.starts_with("From 00:3")),
        "{:?}",
        d.toast()
    );
}

/// A video playing, its controls on.
fn playing(name: &str) -> Driver {
    let h = home(name);
    let film = h.join("Pictures/d.mp4");
    let mut d = Driver::new(Media::with(Source::Fake, h, Some(film)));
    d.pump(300);
    d.frame();
    step(&mut d, "enter");
    assert!(controls(&mut d), "they show as it starts");
    d
}

/// The seek bar and the chips, as a pointer finds them: both or neither.
fn controls(d: &mut Driver) -> bool {
    use gh0st_app::Target;
    d.frame();
    let hits = d.hits();
    let bar = hits.iter().any(|h| matches!(h.1, Target::Raw(_)));
    let chips = hits.iter().any(|h| matches!(h.1, Target::Chip(_)));
    assert_eq!(bar, chips, "the bar and the chips go together");
    bar
}

#[test]
fn the_controls_leave_a_playing_video_and_a_key_brings_them_back() {
    let mut d = playing("controls");
    d.wait(2000);
    assert!(controls(&mut d), "not yet");
    d.wait(1500);
    assert!(!controls(&mut d), "3 s after the last key");
    // A key with nothing to do here.
    step(&mut d, "j");
    assert!(controls(&mut d), "any key");
    d.wait(2000);
    step(&mut d, "j");
    d.wait(2000);
    assert!(controls(&mut d), "each key starts their time again");
    d.wait(1500);
    assert!(!controls(&mut d));
    // 8 shows them, and opens the menu once they show.
    step(&mut d, "8");
    assert!(controls(&mut d) && !d.menu_open());
    step(&mut d, "8");
    assert!(d.menu_open());
}

#[test]
fn a_chips_key_works_while_the_chips_are_out_of_sight() {
    let mut d = playing("bare-chips");
    d.wait(3500);
    assert!(!controls(&mut d));
    step(&mut d, "6");
    assert!(!d.awake(), "6 paused it");
    d.wait(5000);
    assert!(controls(&mut d), "paused, they stay");
    assert!(d.idle_wakes(600_000) <= 11, "with no timer left");
    step(&mut d, "6");
    d.wait(3500);
    assert!(d.awake() && !controls(&mut d), "playing again, they go");
}

#[test]
fn the_controls_stay_under_the_details_and_after_another_app() {
    let mut d = playing("stay");
    step(&mut d, "i");
    d.wait(5000);
    assert!(controls(&mut d), "the details keep them");
    step(&mut d, "i");
    d.wait(3500);
    assert!(!controls(&mut d));
    d.pause().pump(100).resume().wait(5000);
    assert!(controls(&mut d), "back in front it is paused");
}

/// What the menu's Hide controls left in the test's config file.
fn saved_hide(d: &Driver) -> Option<String> {
    let config = d.home().parent().unwrap().join("config.json");
    let text = std::fs::read_to_string(config).ok()?;
    let (_, rest) = text.split_once("\"hide-controls\":")?;
    let end = rest.find([',', '}', '\n'])?;
    Some(rest[..end].trim().to_string())
}

#[test]
fn hide_controls_in_the_menu_sets_how_long_they_stay_and_is_saved() {
    let mut d = playing("hide");
    // Under Play or pause and Speed, in sight with no scrolling.
    step(&mut d, "8\ndown\ndown");
    // From 3 s back to Never.
    step(&mut d, "left\nesc");
    assert_eq!(saved_hide(&d).as_deref(), Some("0"));
    d.wait(20_000);
    assert!(d.awake() && controls(&mut d), "Never: they stay");
    // The menu opens on the same row: on to 3 s, then 5 s.
    step(&mut d, "8\nright\nright");
    assert_eq!(saved_hide(&d).as_deref(), Some("5"));
    step(&mut d, "esc\nj");
    d.wait(3500);
    assert!(controls(&mut d), "not at 3 s");
    d.wait(2000);
    assert!(!controls(&mut d), "at 5 s");
}

#[test]
fn a_video_wound_back_from_its_end_loses_the_controls_again() {
    let mut d = playing("wound-back");
    // To the end, ten seconds a key.
    for _ in 0..60 {
        step(&mut d, "7");
    }
    d.wait(15_000);
    assert!(!d.awake(), "it ended");
    assert!(controls(&mut d), "ended, they stay");
    step(&mut d, "5");
    d.wait(5000);
    assert!(!controls(&mut d), "it plays on, and they go");
}
