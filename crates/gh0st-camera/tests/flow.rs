//! The camera over the fake helper: what a press does on the card, and what
//! a pause lets go of.

use gh0st_app::testing::Driver;
use gh0st_camera::app::Camera;
use gh0st_camera::files::{self, Kind};
use gh0st_camera::helper::Source;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// One test at a time: each app reaps with `waitpid(-1)`, so in one process
/// a test could take another's helper, even one std is still spawning.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("gh0st-camera-flow-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn start(source: Source, name: &str) -> (Driver, PathBuf) {
    let d = dir(name);
    let mut drv = Driver::new(Camera::with(source, d.clone()));
    drv.pump(150);
    (drv, d)
}

fn count(d: &std::path::Path, kind: Kind) -> usize {
    files::list(d).iter().filter(|s| s.kind == kind).count()
}

#[test]
fn enter_saves_a_photo() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "photo");
    drv.keys("enter").pump(150);
    assert_eq!(count(&d, Kind::Photo), 1);
    assert!(drv.lint().is_empty());
}

#[test]
fn a_second_press_while_the_first_photo_saves_takes_another() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "twice");
    drv.listen();
    drv.keys("6").pump(100);
    drv.keys("6").pump(100);
    assert_eq!(
        count(&d, Kind::Photo),
        2,
        "the shutter answers while one saves"
    );
    assert_eq!(
        sounds(&mut drv)
            .iter()
            .filter(|s| s.contains("shutter"))
            .count(),
        2
    );
    drv.keys("6").pump(100);
    assert_eq!(
        count(&d, Kind::Photo),
        2,
        "two may wait to be saved, not three"
    );
    drv.pump(700);
    drv.keys("6").pump(100);
    assert_eq!(
        count(&d, Kind::Photo),
        3,
        "and it shoots again once they are"
    );
}

#[test]
fn the_helper_runs_as_a_process_too() {
    let _one = serial();
    let exe = env!("CARGO_BIN_EXE_gh0st-camera").to_string();
    let (mut drv, d) = start(Source::Exec(vec![exe, "--fake-helper".into()]), "process");
    drv.keys("enter").pump(300);
    assert_eq!(count(&d, Kind::Photo), 1);
}

#[test]
fn the_timer_waits_before_the_shot() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "timer");
    drv.keys("t\nenter").pump(100);
    assert_eq!(count(&d, Kind::Photo), 0);
    drv.wait(3000).pump(150);
    assert_eq!(count(&d, Kind::Photo), 1);
}

#[test]
fn esc_cancels_the_timer_without_leaving() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "cancel");
    drv.keys("t\nenter\nesc").wait(4000).pump(150);
    assert_eq!(count(&d, Kind::Photo), 0);
    assert!(!drv.quit());
}

#[test]
fn the_screen_stays_on_while_the_camera_is_in_front() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "awake");
    drv.pump(100);
    assert!(drv.awake(), "framing a shot");
    drv.keys("tab").pump(100);
    drv.keys("enter").wait(400).pump(100);
    assert!(drv.awake());
    drv.keys("enter").pump(150);
    // A board is slower to hear the helper stop.
    for _ in 0..20 {
        if count(&d, Kind::Video) == 1 {
            break;
        }
        drv.pump(50);
    }
    assert!(
        drv.awake(),
        "a recording ended, the camera is still in front"
    );
    assert_eq!(count(&d, Kind::Video), 1);
    drv.pause();
    assert!(!drv.awake(), "behind another app");
    drv.resume();
    assert!(drv.awake());
}

/// Opens the menu and flips Shutter sound, the camera's last row, above
/// Help and Close app.
const MENU_SHUTTER_SOUND: &str = "8\nfn+f\nfn+f\nfn+f\nenter\nesc";

/// The sounds the camera asked the shell for since the last call.
fn sounds(drv: &mut Driver) -> Vec<String> {
    drv.heard()
        .into_iter()
        .filter(|m| m.starts_with("sound"))
        .collect()
}

#[test]
fn a_photo_clicks_and_the_finders_keys_make_none() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "click");
    drv.listen();
    drv.keys("z\nc\nx\nenter").pump(150);
    assert_eq!(sounds(&mut drv), ["sound shutter"]);
    assert_eq!(count(&d, Kind::Photo), 1);
}

#[test]
fn the_timer_counts_each_second_then_clicks() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "count");
    drv.listen();
    drv.keys("t\nenter").wait(3000).pump(150);
    assert_eq!(
        sounds(&mut drv),
        ["sound count", "sound count", "sound count", "sound shutter"]
    );
    assert_eq!(count(&d, Kind::Photo), 1);
}

#[test]
fn recording_starts_after_its_sound_and_ends_with_one() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "recsound");
    drv.listen();
    drv.keys("tab\nenter").pump(100);
    assert_eq!(sounds(&mut drv), ["sound rec-start"]);
    assert_eq!(drv.status(), None, "the film waits for the beep");
    drv.wait(400).pump(150);
    assert_eq!(drv.status().as_deref(), Some("REC"));
    drv.keys("enter");
    for _ in 0..20 {
        if count(&d, Kind::Video) == 1 {
            break;
        }
        drv.pump(50);
    }
    drv.pump(100);
    assert_eq!(count(&d, Kind::Video), 1);
    assert_eq!(
        sounds(&mut drv),
        ["sound rec-stop"],
        "once the file is shut"
    );
}

#[test]
fn a_second_press_before_the_film_starts_calls_it_off() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "recoff");
    drv.keys("tab\nenter\nenter").wait(1000).pump(150);
    assert_eq!(drv.status(), None);
    assert_eq!(count(&d, Kind::Video), 0);
}

#[test]
fn the_gallery_calls_off_a_recording_waiting_on_its_beep() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "recgallery");
    // A photo first: an empty gallery doesn't open.
    drv.keys("enter").pump(150);
    drv.keys("tab\nenter\np").wait(600).pump(150);
    assert_eq!(drv.title(), "Gallery");
    assert_eq!(drv.status(), None);
    assert_eq!(count(&d, Kind::Video), 0);
}

#[test]
fn the_gallery_calls_off_the_timer() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "timergallery");
    drv.keys("enter").pump(150);
    drv.listen();
    drv.keys("t\nenter\np").wait(4000).pump(150);
    assert_eq!(sounds(&mut drv), ["sound count"]);
    assert_eq!(count(&d, Kind::Photo), 1);
}

#[test]
fn a_helper_that_dies_calls_off_the_timer() {
    let _one = serial();
    let exe = env!("CARGO_BIN_EXE_gh0st-camera").to_string();
    // The fake helper as a process that is killed two seconds in.
    let script = "\"$0\" --fake-helper & sleep 2; kill $!".to_string();
    let argv = vec!["/bin/sh".into(), "-c".into(), script, exe];
    let (mut drv, d) = start(Source::Exec(argv), "dies");
    drv.pump(350);
    drv.listen();
    drv.keys("t\nenter").pump(2500);
    drv.wait(4000).pump(150);
    assert_eq!(
        sounds(&mut drv),
        ["sound count"],
        "no more beeps, no shutter"
    );
    assert_eq!(count(&d, Kind::Photo), 0);
}

#[test]
fn shutter_sound_off_in_the_menu_is_quiet_and_films_at_once() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "nosound");
    drv.listen();
    drv.keys(MENU_SHUTTER_SOUND).pump(100);
    drv.keys("enter").pump(150);
    assert_eq!(count(&d, Kind::Photo), 1);
    drv.keys("tab\nenter").pump(150);
    assert_eq!(drv.status().as_deref(), Some("REC"), "no beep to wait for");
    assert!(sounds(&mut drv).is_empty());
}

#[test]
fn with_system_sounds_off_it_is_quiet_and_films_at_once() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "nosystem");
    drv.listen();
    // Settings turned them off while the camera was behind.
    let config = drv.home().parent().unwrap().join("config.json");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(&config, r#"{"gh0st": {"sounds": false}}"#).unwrap();
    drv.pause().resume().pump(150);
    drv.keys("enter").pump(150);
    assert_eq!(count(&d, Kind::Photo), 1);
    drv.keys("tab\nenter").pump(150);
    assert_eq!(drv.status().as_deref(), Some("REC"));
    assert!(sounds(&mut drv).is_empty());
}

#[test]
fn a_pause_ends_the_recording_and_rests() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "pause");
    drv.keys("tab\nenter").wait(400).pump(150);
    assert!(drv.awake());
    drv.pause().pump(150);
    assert!(!drv.awake());
    assert_eq!(count(&d, Kind::Video), 1);
    // Stopped, the camera wakes for nothing.
    assert_eq!(drv.idle_wakes(30_000), 0);
    drv.resume().pump(150);
    drv.keys("enter").wait(400).pump(150);
    assert!(drv.awake(), "recording again after the return");
}

#[test]
fn a_held_six_in_review_deletes_the_shot() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "delete");
    drv.keys("enter").pump(150);
    drv.keys("enter").pump(150);
    assert_eq!(count(&d, Kind::Photo), 2);
    drv.keys("p").pump(100);
    // A tap is not enough.
    drv.keys("6").pump(50);
    assert_eq!(count(&d, Kind::Photo), 2);
    drv.keys("down 6").wait(1000).keys("up 6").pump(50);
    assert_eq!(count(&d, Kind::Photo), 1);
    assert!(drv.lint().is_empty());
}

#[test]
fn without_a_camera_enter_does_nothing() {
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: false }, "lite");
    drv.keys("enter").pump(100);
    assert_eq!(count(&d, Kind::Photo), 0);
    assert!(drv.lint().is_empty());
}

#[test]
fn a_missing_helper_is_said_not_crashed() {
    let _one = serial();
    let (mut drv, d) = start(
        Source::Exec(vec!["/nonexistent/gh0st-camd".into()]),
        "missing",
    );
    drv.keys("enter").pump(50);
    assert_eq!(count(&d, Kind::Photo), 0);
    assert!(drv.lint().is_empty());
}

/// The C++ helper over the same wire, when `GH0ST_CAMD_TEST` names a
/// build of it: `make -C crates/gh0st-camera/camd stub O=$PWD/target/camd`
/// gives one with a test-pattern sensor.
#[test]
fn the_cpp_helper_speaks_the_same_wire() {
    let _one = serial();
    let Ok(exe) = std::env::var("GH0ST_CAMD_TEST") else {
        eprintln!("skipped: GH0ST_CAMD_TEST is not set");
        return;
    };
    let (mut drv, d) = start(Source::Exec(vec![exe]), "cpp");
    drv.keys("enter").pump(1500);
    let shots = files::list(&d);
    assert_eq!(shots.len(), 1, "one photo");
    let jpeg = std::fs::read(&shots[0].path).unwrap();
    assert_eq!(
        &jpeg[..4],
        b"\xff\xd8\xff\xe1",
        "a JPEG that opens with EXIF"
    );
    assert_eq!(&jpeg[6..12], b"Exif\0\0");
    assert!(std::fs::read_dir(&d).unwrap().count() == 1, "no .part left");
    assert!(drv.lint().is_empty());
    drv.pause().pump(300);
    assert_eq!(drv.idle_wakes(30_000), 0);
    drv.resume().pump(300);
    drv.keys("enter").pump(1500);
    assert_eq!(count(&d, Kind::Photo), 2, "shoots again after the return");
    // Mono, seventh of the looks: the preview turns grey, and a photo takes it.
    let grey = |drv: &mut Driver| {
        drv.frame().row(85)[110..210].iter().all(|&c| {
            let [r, g, b] = gh0st_ui::color::to_rgb8(c);
            r.abs_diff(g) <= 12 && g.abs_diff(b) <= 12
        })
    };
    assert!(!grey(&mut drv), "the test pattern has colour");
    drv.keys("l\nl\nl\nl\nl\nl\nl").pump(600);
    assert!(grey(&mut drv), "the preview shows the look");
    drv.keys("enter").pump(2500);
    assert_eq!(count(&d, Kind::Photo), 3, "a photo with a look");
    // A press while the sensor takes a photo shoots once the preview is back.
    drv.keys("enter\nenter").pump(3000);
    assert_eq!(count(&d, Kind::Photo), 5, "two quick presses, two photos");
}

#[test]
fn a_video_plays_pauses_and_stops_in_the_gallery() {
    let _one = serial();
    let (mut drv, _d) = start(Source::Fake { camera: true }, "play");
    drv.keys("tab\nenter").wait(400).pump(1200);
    drv.keys("enter").pump(150);
    drv.keys("p").pump(200);
    drv.keys("enter").pump(200);
    let poster = drv.frame().pixels().to_vec();
    drv.keys("enter").pump(1500);
    let playing = drv.frame().pixels().to_vec();
    assert_ne!(poster, playing, "the picture moves");
    assert!(drv.lint().is_empty());
    drv.keys("enter").pump(150);
    let paused = drv.frame().pixels().to_vec();
    drv.pump(1000);
    assert_eq!(paused, drv.frame().pixels(), "a pause holds the picture");
    // Paused, nothing wakes the app.
    assert_eq!(drv.idle_wakes(5_000), 0);
    drv.keys("esc").pump(1000);
    // Back in the grid, nothing plays: the top bar's clock at most.
    assert!(drv.idle_wakes(5_000) <= 1);
}

#[test]
fn the_cpp_helper_plays_a_video() {
    let _one = serial();
    let Ok(exe) = std::env::var("GH0ST_CAMD_TEST") else {
        eprintln!("skipped: GH0ST_CAMD_TEST is not set");
        return;
    };
    let d = dir("cpp-play");
    std::fs::create_dir_all(&d).unwrap();
    let video = d.join(format!("{}.mp4", files::stem("VID", 1_795_430_000)));
    let made = std::process::Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i"])
        .arg("testsrc2=size=1280x720:rate=30")
        .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000"])
        .args([
            "-t", "3", "-c:v", "libx264", "-bf", "0", "-g", "30", "-pix_fmt", "yuv420p",
        ])
        .args(["-c:a", "aac", "-ac", "1"])
        .arg(&video)
        .status();
    if !made.is_ok_and(|s| s.success()) {
        eprintln!("skipped: no ffmpeg to make a video");
        return;
    }
    let mut drv = Driver::new(Camera::with(Source::Exec(vec![exe]), d.clone()));
    drv.pump(300);
    drv.keys("p").pump(300);
    drv.keys("enter").pump(300);
    let poster = drv.frame().pixels().to_vec();
    drv.keys("enter").pump(1200);
    let first = drv.frame().pixels().to_vec();
    drv.pump(500);
    assert_ne!(poster, first, "the video's picture is up");
    assert_ne!(first, drv.frame().pixels(), "and it moves");
    assert!(drv.lint().is_empty());
    drv.keys("enter").pump(200);
    let paused = drv.frame().pixels().to_vec();
    drv.pump(600);
    assert_eq!(paused, drv.frame().pixels(), "a pause holds the picture");
    drv.keys("esc").pump(300);
}

/// The look the camera saved, from the test's config file.
fn saved_look(drv: &Driver) -> Option<String> {
    let config = drv.home().parent().unwrap().join("config.json");
    let text = std::fs::read_to_string(config).ok()?;
    let at = text.find("\"look\"")?;
    let rest = &text[at + 6..];
    let start = rest.find('"')? + 1;
    let end = rest[start..].find('"')?;
    Some(rest[start..start + end].to_string())
}

#[test]
fn l_steps_the_look_round_and_keeps_it() {
    let _one = serial();
    let (mut drv, _) = start(Source::Fake { camera: true }, "look");
    drv.keys("l\nl").pump(50);
    assert_eq!(saved_look(&drv).as_deref(), Some("neg"));
    drv.keys("l\nl\nl\nl\nl\nl\nl").pump(50);
    assert_eq!(
        saved_look(&drv).as_deref(),
        Some("standard"),
        "nine steps go round"
    );
    assert!(drv.lint().is_empty());
}

#[test]
fn the_look_rows_full_list_picks_one_and_keeps_it() {
    let _one = serial();
    let (mut drv, _) = start(Source::Fake { camera: true }, "look-list");
    // Mode, Zoom, Light, Gallery, Scan QR code, Timer, Grid, then Look.
    let look = "8\nfn+x\nfn+x\nfn+x\nfn+x\nfn+x\nfn+x\nfn+x\nenter";
    // Digits stop at 7: the ninth row is reached with Down.
    drv.keys(look)
        .keys("fn+x\nfn+x\nfn+x\nfn+x\nfn+x\nfn+x\nfn+x\nfn+x\nenter")
        .pump(50);
    assert!(!drv.menu_open());
    assert_eq!(saved_look(&drv).as_deref(), Some("faded"));
    drv.keys(look).keys("2").pump(50);
    assert_eq!(saved_look(&drv).as_deref(), Some("slide"));
}

#[test]
fn video_has_no_look() {
    let _one = serial();
    let (mut drv, _) = start(Source::Fake { camera: true }, "look-video");
    drv.keys("l").pump(50);
    drv.keys("tab").pump(150);
    drv.keys("l\nl").pump(50);
    assert_eq!(saved_look(&drv).as_deref(), Some("slide"));
}

/// What the frame marked as tiles of the gallery, with their places.
fn cells(drv: &mut Driver) -> Vec<(gh0st_ui::Rect, usize)> {
    drv.hits()
        .into_iter()
        .filter_map(|(r, t)| match t {
            gh0st_app::Target::Cell { i, .. } => Some((r, i)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_tile_pressed_selects_it_and_its_release_opens_it() {
    let _one = serial();
    let (mut drv, _d) = start(Source::Fake { camera: true }, "tile");
    drv.keys("enter").pump(150);
    drv.keys("enter").pump(150);
    drv.keys("p").pump(200);
    let tiles = cells(&mut drv);
    assert_eq!(tiles.len(), 2);
    let r = tiles[1].0;
    drv.click(r.x + r.w / 2, r.y + r.h / 2).pump(200);
    assert!(
        cells(&mut drv).is_empty(),
        "the shot opened on the whole screen"
    );
    drv.keys("esc").pump(200);
    let at = drv.hits().into_iter().find_map(|(_, t)| match t {
        gh0st_app::Target::Cell { at, .. } => Some(at),
        _ => None,
    });
    assert_eq!(at, Some(1), "the one pressed");
}

#[test]
fn a_press_on_either_half_of_a_shot_steps_and_on_the_bar_seeks() {
    let _one = serial();
    let (mut drv, _d) = start(Source::Fake { camera: true }, "halves");
    drv.keys("enter").pump(150);
    drv.keys("tab\nenter").wait(400).pump(1200);
    drv.keys("enter").pump(150);
    // The video is the newest: first in the gallery, the photo second.
    drv.keys("p").pump(200);
    drv.keys("enter").pump(200);
    let b = drv.frame().bounds();
    drv.click(b.w * 3 / 4, b.h / 2).pump(200);
    drv.keys("esc").pump(200);
    let at = drv.hits().into_iter().find_map(|(_, t)| match t {
        gh0st_app::Target::Cell { at, .. } => Some(at),
        _ => None,
    });
    assert_eq!(at, Some(1), "the right half is the older shot");
    drv.keys("left\nenter").pump(200);
    drv.keys("enter").pump(300);
    let bar = drv
        .hits()
        .into_iter()
        .find(|h| matches!(h.1, gh0st_app::Target::Raw(_)))
        .map(|h| h.0)
        .expect("the bar takes a pointer");
    let accent = gh0st_ui::theme::MINT.accent;
    let (x, y) = (bar.x + bar.w * 3 / 4, bar.y + bar.h / 2);
    assert_ne!(drv.frame().get(x, y), accent);
    drv.click(bar.x + bar.w * 4 / 5, y).pump(100);
    assert_eq!(drv.frame().get(x, y), accent, "it went four fifths in");
}

#[test]
fn the_light_slider_follows_a_drag() {
    let _one = serial();
    let (mut drv, _d) = start(Source::Fake { camera: true }, "slider-drag");
    drv.keys("7").pump(100);
    let r = drv
        .hits()
        .into_iter()
        .find(|h| matches!(h.1, gh0st_app::Target::Raw(_)))
        .map(|h| h.0)
        .expect("the light's slider takes a pointer");
    let accent = gh0st_ui::theme::MINT.accent;
    let (end, y) = (r.right() - 2, r.y + r.h / 2 + 1);
    drv.press(r.x + r.w / 2, y).pump(100);
    assert_ne!(drv.frame().get(end, y), accent);
    drv.move_to(r.right() + 30, y).pump(100);
    assert_eq!(
        drv.frame().get(end, y),
        accent,
        "past the end it stops there"
    );
    drv.release(r.right() + 30, y).pump(100);
    assert_eq!(drv.frame().get(end, y), accent);
}

#[test]
fn a_press_on_the_light_slider_sets_the_light() {
    let _one = serial();
    let (mut drv, _d) = start(Source::Fake { camera: true }, "slider");
    drv.keys("7").pump(100);
    let r = drv
        .hits()
        .into_iter()
        .find(|h| matches!(h.1, gh0st_app::Target::Raw(_)))
        .map(|h| h.0)
        .expect("the light's slider takes a pointer");
    let accent = gh0st_ui::theme::MINT.accent;
    let (end, y) = (r.right() - 2, r.y + r.h / 2 + 1);
    assert_ne!(
        drv.frame().get(end, y),
        accent,
        "at 0 the knob is in the middle"
    );
    drv.click(r.right() - 1, y).pump(100);
    assert_eq!(drv.frame().get(end, y), accent, "+2, at the end");
    drv.click(r.x, y).pump(100);
    assert_eq!(
        drv.frame().get(r.x + 1, y),
        accent,
        "\u{2212}2, at the start"
    );
    assert!(drv.lint().is_empty());
    // Its Esc pill closes it.
    let esc = gh0st_app::codes::ESC;
    let pill = drv
        .hits()
        .into_iter()
        .find(|h| h.1 == gh0st_app::Target::Key(esc))
        .map(|h| h.0)
        .expect("Esc takes a pointer");
    drv.click(pill.x + 2, pill.y + 2).pump(100);
    let raw = drv
        .hits()
        .into_iter()
        .any(|h| matches!(h.1, gh0st_app::Target::Raw(_)));
    assert!(!raw, "the slider is gone");
}

#[test]
fn a_pointer_works_the_rails() {
    let _one = serial();
    let (mut drv, _d) = start(Source::Fake { camera: true }, "rails");
    let keys = |drv: &mut Driver| -> Vec<u16> {
        drv.hits()
            .into_iter()
            .filter_map(|(_, t)| match t {
                gh0st_app::Target::Key(k) => Some(k),
                _ => None,
            })
            .collect()
    };
    use gh0st_app::codes::{C, F, X, Z};
    let printed = keys(&mut drv);
    for k in [Z, C, X, F] {
        assert!(printed.contains(&k), "each printed key takes a pointer");
    }
    let raw = |drv: &mut Driver| {
        drv.hits()
            .into_iter()
            .any(|h| matches!(h.1, gh0st_app::Target::Raw(_)))
    };
    // The light's value opens its slider.
    let w = drv.frame().bounds().w;
    drv.click(w - 20, 70).pump(100);
    assert!(raw(&mut drv), "the light control is open");
    drv.keys("esc").pump(100);
    // The last shot opens the gallery.
    drv.keys("enter").pump(300);
    let h = drv.frame().bounds().h;
    drv.click(20, h - 40).pump(200);
    assert_eq!(cells(&mut drv).len(), 1, "the gallery, with the shot");
}

#[test]
fn the_mouse_deletes_with_a_held_chip_and_closes_from_the_menu() {
    use gh0st_app::Target;
    let _one = serial();
    let (mut drv, d) = start(Source::Fake { camera: true }, "mouse-delete");
    drv.keys("enter").pump(150);
    drv.keys("enter").pump(150);
    assert_eq!(count(&d, Kind::Photo), 2);
    drv.keys("p").pump(100);
    let chip = drv
        .hits()
        .iter()
        .find(|(_, t)| *t == Target::Chip(6))
        .map(|h| h.0)
        .expect("Delete on 6");
    let (x, y) = (chip.x + chip.w / 2, chip.y + chip.h / 2);
    drv.click(x, y).pump(50);
    assert_eq!(count(&d, Kind::Photo), 2, "a click is too short");
    drv.press(x, y).wait(1000).release(x, y).pump(50);
    assert_eq!(count(&d, Kind::Photo), 1);
    // The right button's menu, then its Delete row.
    drv.keys("rclick 160 80").pump(50);
    assert!(drv.menu_open());
    let rows: Vec<_> = drv
        .hits()
        .iter()
        .filter(|(_, t)| matches!(t, Target::Row { list: 255, .. }))
        .map(|h| h.0)
        .collect();
    // Close app asks first: one click arms it, the second closes.
    let row = rows[rows.len() - 1];
    let (x, y) = (row.x + 10, row.y + row.h / 2);
    drv.click(x, y).pump(50);
    assert!(drv.menu_open() && !drv.quit(), "it says press again");
    assert!(drv.lint().is_empty());
    drv.click(x, y).pump(50);
    assert!(drv.quit());
}

const WIFI: &str = "WIFI:T:WPA;S:Home;P:password1;;";

fn shot(drv: &mut Driver, name: &str) {
    assert!(drv.lint().is_empty(), "{name}: {:?}", drv.lint());
    if let Some(dir) = std::env::var_os("SHOTS") {
        drv.save(&PathBuf::from(dir).join(format!("{name}.png")))
            .unwrap();
    }
}

#[test]
fn a_wifi_code_goes_to_the_portal_and_the_scanner_stays() {
    let _one = serial();
    const NEXT: &str = "WIFI:T:WPA;S:Cafe;P:password2;;";
    let codes = "WIFI:T:WPA;S:Home;P:password1;;\nWIFI:T:WPA;S:Home;P:password1;;\nWIFI:T:WPA;S:Cafe;P:password2;;";
    let (mut drv, d) = start(Source::Code(Some(codes)), "scan-wifi");
    drv.keys("q").pump(300);
    assert_eq!(drv.opened_uris(), [WIFI]);
    drv.pause().pump(100);
    drv.resume().pump(300);
    assert_eq!(drv.title(), "Scan QR code");
    assert_eq!(drv.opened_uris().len(), 1, "still in view, not asked again");
    shot(&mut drv, "scan-again");
    drv.pause().pump(100);
    drv.resume().pump(300);
    assert_eq!(drv.opened_uris(), [WIFI, NEXT], "another one is");
    drv.keys("esc").pump(300);
    assert_eq!(drv.title(), "Camera");
    drv.keys("enter").pump(700);
    assert_eq!(count(&d, Kind::Photo), 1, "and it takes photos again");
}

#[test]
fn a_web_code_is_asked_about_first() {
    let _one = serial();
    const URL: &str = "https://example.com/menu?table=4";
    let (mut drv, _) = start(Source::Code(Some(URL)), "scan-web");
    drv.keys("q").pump(300);
    assert_eq!(drv.dialog().unwrap().0, "Open example.com?");
    shot(&mut drv, "scan-link");
    assert!(drv.opened_uris().is_empty(), "not before the yes");
    drv.keys("esc").pump(300);
    assert!(drv.opened_uris().is_empty() && drv.dialog().is_none());
    assert_eq!(drv.title(), "Scan QR code");
    // The scanner opened anew asks about it again.
    drv.keys("esc").pump(300);
    drv.keys("q").pump(300);
    drv.keys("enter").pump(100);
    assert_eq!(drv.opened_uris(), [URL]);
}

#[test]
fn after_a_no_the_next_code_is_read() {
    let _one = serial();
    let codes = "https://example.com/a\nhttps://example.org/b";
    let (mut drv, _) = start(Source::Code(Some(codes)), "scan-next");
    drv.keys("q").pump(300);
    assert_eq!(drv.dialog().unwrap().0, "Open example.com?");
    drv.keys("esc").pump(300);
    assert_eq!(drv.dialog().unwrap().0, "Open example.org?");
}

#[test]
fn a_long_web_address_fits_its_question() {
    let _one = serial();
    const URL: &str = "https://a-rather-long-name.of-a-site.example.com/with/a/path/that/goes/on/and/on/and/on?and=has&more=after";
    let (mut drv, _) = start(Source::Code(Some(URL)), "scan-long");
    drv.keys("q").pump(300);
    let title = drv.dialog().unwrap().0.to_string();
    assert!(title.ends_with("a-site.example.com?"), "{title}");
    shot(&mut drv, "scan-long");
    drv.keys("enter").pump(100);
    assert_eq!(drv.opened_uris(), [URL], "whole");
}

#[test]
fn other_codes_keep_the_scanner_open_and_esc_leaves_it() {
    let _one = serial();
    for (i, code) in [
        "",
        "just some text",
        "tel:123",
        "WIFI:T:WEP;S:Old;P:12345;;",
        "WIFI:T:WPA2-EAP;S:Corp;;",
    ]
    .into_iter()
    .enumerate()
    {
        let (mut drv, d) = start(Source::Code(Some(code)), "scan-other");
        drv.keys("q").pump(300);
        assert_eq!(drv.title(), "Scan QR code", "{code}");
        shot(&mut drv, &format!("scan-{i}"));
        // The shutter and the bin have no place here.
        drv.keys("6\nenter").pump(300);
        assert_eq!(count(&d, Kind::Photo), 0);
        drv.keys("esc").pump(300);
        assert_eq!(drv.title(), "Camera");
        assert!(drv.opened_uris().is_empty() && !drv.quit());
    }
}

#[test]
fn without_the_reader_the_scanner_says_so_and_closes() {
    let _one = serial();
    let (mut drv, d) = start(Source::Code(None), "scan-none");
    drv.keys("q").pump(300);
    assert_eq!(drv.toast(), Some("The QR reader is missing"));
    assert_eq!(drv.title(), "Camera");
    drv.keys("enter").pump(700);
    assert_eq!(count(&d, Kind::Photo), 1);
}

#[test]
fn the_scanner_lets_the_screen_go_dark_after_a_while() {
    let _one = serial();
    let (mut drv, _) = start(Source::Code(Some("")), "scan-awake");
    drv.keys("q").pump(200);
    assert!(drv.awake());
    drv.wait(180_100);
    assert!(!drv.awake());
    // Back from another app it starts over, and ends again.
    drv.pause().pump(100);
    drv.resume().pump(200);
    assert!(drv.awake());
    drv.wait(180_100);
    assert!(!drv.awake());
    drv.keys("esc").pump(100);
    assert!(drv.awake(), "the viewfinder keeps it on");
}
