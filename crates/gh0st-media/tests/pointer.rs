//! A pointer on Media, and the grid on a bigger screen.

use gh0st_app::Target;
use gh0st_app::testing::Driver;
use gh0st_media::app::Media;
use gh0st_media::helper::Source;
use gh0st_ui::Rect;
use gh0st_ui::theme::MINT;
use std::path::PathBuf;

/// A home whose Pictures holds `n` pictures, the first the newest.
fn home(name: &str, n: usize) -> PathBuf {
    use std::time::{Duration, SystemTime};
    let h = std::env::temp_dir().join(format!("gh0st-media-pointer-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&h);
    let pics = h.join("Pictures");
    std::fs::create_dir_all(&pics).unwrap();
    for i in 0..n {
        let f = std::fs::File::create(pics.join(format!("p{i:02}.jpg"))).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(60 * (i as u64 + 1)))
            .unwrap();
    }
    h
}

/// Each key, then time and a frame, as on the device.
fn step(d: &mut Driver, keys: &str) {
    for k in keys.lines() {
        d.keys(k);
        d.pump(300);
        d.frame();
    }
}

fn cells(d: &mut Driver) -> Vec<(Rect, usize)> {
    d.hits()
        .into_iter()
        .filter_map(|(r, t)| match t {
            Target::Cell { i, .. } => Some((r, i)),
            _ => None,
        })
        .collect()
}

fn centre(r: Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

#[test]
fn a_tile_pressed_selects_it_and_its_release_opens_it() {
    let h = home("open", 6);
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    step(&mut d, "x\nenter");
    let (r, _) = cells(&mut d).into_iter().find(|c| c.1 == 3).unwrap();
    let (x, y) = centre(r);
    d.press(x, y).pump(100);
    assert!(d.recent().is_empty(), "a press only selects");
    d.release(x, y).pump(300);
    assert_eq!(d.recent().first(), Some(&h.join("Pictures/p03.jpg")));
}

#[test]
fn a_bigger_screen_shows_more_tiles_each_with_its_picture() {
    let h = home("big", 120);
    let mut d = Driver::sized(Media::with(Source::Fake, h, None), 640, 344);
    d.pump(300);
    d.frame();
    step(&mut d, "x\nenter");
    let surface = MINT.surface;
    let check = |d: &mut Driver| {
        let shown = cells(d);
        assert!(shown.len() > 15, "more than the panel's 5x3");
        let f = d.frame();
        for (r, i) in &shown {
            let (x, y) = centre(*r);
            assert_ne!(f.get(x, y), surface, "tile {i} has its picture");
        }
        shown
    };
    check(&mut d);
    // Down to the last row: the selection stays on screen.
    for _ in 0..30 {
        d.keys("x");
    }
    d.pump(600);
    let shown = check(&mut d);
    assert!(shown.iter().any(|c| c.1 == 119), "the last tile shows");
    assert!(d.lint().is_empty(), "{:?}", d.lint());
}

/// The grid's selection, as its last frame marked it.
fn selected(d: &mut Driver) -> Option<usize> {
    d.hits().into_iter().find_map(|(_, t)| match t {
        Target::Cell { at, .. } => Some(at),
        _ => None,
    })
}

#[test]
fn a_press_on_either_half_of_a_picture_steps_through_the_folder() {
    let h = home("halves", 4);
    let mut d = Driver::new(Media::with(Source::Fake, h.clone(), None));
    d.pump(300);
    d.frame();
    step(&mut d, "x\nenter\nc\nenter");
    let b = d.frame().bounds();
    let (w, mid) = (b.w, b.h / 2);
    d.click(w * 3 / 4, mid).pump(300);
    step(&mut d, "esc");
    assert_eq!(selected(&mut d), Some(2), "the right half is the next");
    step(&mut d, "enter");
    d.click(w / 4, mid).pump(300);
    d.click(w / 4, mid).pump(300);
    step(&mut d, "esc");
    assert_eq!(selected(&mut d), Some(0), "the left half the one before");
}

#[test]
fn a_press_on_the_seek_bar_goes_to_that_place() {
    let h = home("seek", 0);
    let film = h.join("Pictures/walk.mp4");
    std::fs::write(&film, b"x").unwrap();
    let mut d = Driver::new(Media::with(Source::Fake, h, Some(film)));
    d.pump(300);
    d.frame();
    step(&mut d, "enter");
    let bar = d
        .hits()
        .into_iter()
        .find(|h| matches!(h.1, Target::Raw(_)))
        .map(|h| h.0)
        .expect("the bar takes a pointer");
    let accent = MINT.accent;
    let (x, y) = (bar.x + bar.w * 3 / 4, bar.y + bar.h / 2);
    assert_ne!(
        d.frame().get(x, y),
        accent,
        "early on, the line is not done there"
    );
    d.click(bar.x + bar.w * 4 / 5, y).pump(100);
    assert_eq!(d.frame().get(x, y), accent, "it went four fifths in");
}

#[test]
fn a_drag_on_the_seek_bar_shows_where_it_goes_and_seeks_on_the_release() {
    let h = home("drag", 0);
    let film = h.join("Pictures/walk.mp4");
    std::fs::write(&film, b"x").unwrap();
    let mut d = Driver::new(Media::with(Source::Fake, h, Some(film)));
    d.pump(300);
    d.frame();
    step(&mut d, "enter");
    let bar = d
        .hits()
        .into_iter()
        .find(|h| matches!(h.1, Target::Raw(_)))
        .map(|h| h.0)
        .expect("the bar takes a pointer");
    let accent = MINT.accent;
    let (x, y) = (bar.x + bar.w * 3 / 4, bar.y + bar.h / 2);
    d.press(bar.x + 1, y)
        .move_to(bar.x + bar.w * 4 / 5, y)
        .pump(100);
    assert_eq!(d.frame().get(x, y), accent, "the bar follows the drag");
    // A pause cuts it short: back where it plays, no seek.
    d.pause().resume().pump(100);
    assert_ne!(d.frame().get(x, y), accent, "a cut drag seeks nowhere");
    // Let go off the bar, it still seeks where the drag was.
    d.press(bar.x + 1, y).move_to(bar.x + bar.w * 4 / 5, y);
    d.release(bar.x + bar.w * 4 / 5, 0).pump(100);
    assert_eq!(d.frame().get(x, y), accent, "it went four fifths in");
}

/// Where the screen has room, the grid shows the selected file's date and
/// size under it.
#[test]
fn a_taller_screen_shows_the_selected_file_s_detail() {
    let h = home("detail", 3);
    std::fs::write(h.join("Pictures/p01.jpg"), vec![0u8; 3_000_000]).unwrap();
    let mut d = Driver::sized(Media::with(Source::Fake, h, None), 320, 240);
    d.pump(300);
    d.frame();
    step(&mut d, "x\nenter");
    let strip = |d: &mut Driver| {
        let c = d.frame();
        (170..200)
            .flat_map(|y| (0..320).map(move |x| (x, y)))
            .map(|(x, y)| c.get(x, y))
            .collect::<Vec<_>>()
    };
    let first = strip(&mut d);
    step(&mut d, "c");
    assert_ne!(strip(&mut d), first, "another file, another size");
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    let below = cells(&mut d).iter().map(|c| c.0.bottom()).max();
    assert!(below < Some(170), "the grid stays above it");
}

#[test]
fn the_chips_over_a_picture_win_over_its_halves() {
    let h = home("chips", 4);
    let mut d = Driver::new(Media::with(Source::Fake, h, None));
    d.pump(300);
    d.frame();
    step(&mut d, "x\nenter\nc\nenter");
    let chip = |d: &mut Driver, n: u8| {
        d.hits()
            .into_iter()
            .find(|h| h.1 == Target::Chip(n))
            .map(|h| centre(h.0))
            .unwrap()
    };
    let (x, y) = chip(&mut d, 7);
    d.click(x, y).pump(300);
    let (x, y) = chip(&mut d, 8);
    d.click(x, y).pump(100);
    assert!(d.menu_open(), "8 opens the menu");
    step(&mut d, "esc\nesc");
    assert_eq!(selected(&mut d), Some(1), "no half stepped the picture");
}

#[test]
fn the_grid_keeps_its_rows_as_the_detail_changes() {
    let h = home("rows", 80);
    std::fs::create_dir_all(h.join("Pictures/Trip")).unwrap();
    let mut d = Driver::sized(Media::with(Source::Fake, h, None), 640, 344);
    d.pump(300);
    d.frame();
    step(&mut d, "x\nenter");
    let on_folder = cells(&mut d).len();
    // A file, then the same one opened and back, its pixels known.
    step(&mut d, "c");
    assert_eq!(cells(&mut d).len(), on_folder, "a file's detail");
    step(&mut d, "enter\nesc");
    assert_eq!(cells(&mut d).len(), on_folder, "once probed");
}

#[test]
fn a_press_on_a_bare_video_only_brings_the_controls_back() {
    let h = home("bare", 0);
    let film = h.join("Pictures/walk.mp4");
    std::fs::write(&film, b"x").unwrap();
    let mut d = Driver::new(Media::with(Source::Fake, h, Some(film)));
    d.pump(300);
    d.frame();
    step(&mut d, "enter");
    let find = |d: &mut Driver| {
        d.frame();
        let bar = d.hits().into_iter().find(|h| matches!(h.1, Target::Raw(_)));
        bar.map(|h| h.0)
    };
    let bar = find(&mut d).expect("the bar shows");
    d.wait(3500);
    assert!(find(&mut d).is_none(), "gone");
    let (x, y) = (bar.x + bar.w * 3 / 4, bar.y + bar.h / 2);
    d.click(bar.x + bar.w * 4 / 5, y).pump(100);
    assert!(find(&mut d).is_some(), "back");
    assert_ne!(d.frame().get(x, y), MINT.accent, "with no seek");
    // A drag outlasts their time.
    d.press(bar.x + 1, y)
        .move_to(bar.x + bar.w * 4 / 5, y)
        .wait(5000);
    assert!(find(&mut d).is_some(), "held");
    assert_eq!(d.frame().get(x, y), MINT.accent, "where the drag is");
}
