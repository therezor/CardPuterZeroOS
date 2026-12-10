//! The Desktop app's page over a fake TV: what each key sends.

use gh0st_app::testing::Driver;
use gh0st_desktop::app::App;
use gh0st_desktop::fake::{Fake, Log};
use gh0st_desktop::menu::APPS;

fn drive(fake: Fake) -> (Driver, Log) {
    let log = fake.log.clone();
    let mut d = Driver::new(App::with_apps(Box::new(fake), APPS.to_vec()));
    // A list learns its rows when drawn.
    d.wait(50);
    (d, log)
}

fn running() -> (Driver, Log) {
    drive(Fake::running(&[("foot", "foot"), ("mousepad", "Notes")]))
}

/// The log since the last call.
fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

#[test]
fn enter_starts_the_desktop() {
    let (mut d, log) = drive(Fake::new());
    d.keys("enter");
    assert_eq!(take(&log), ["start Fixed(1280, 720)"]);
    assert_eq!(d.status().as_deref(), Some("TV"));
}

#[test]
fn unplugged_says_so_and_enter_does_nothing() {
    let (mut d, log) = drive(Fake::unplugged());
    d.keys("enter");
    assert!(take(&log).is_empty());
}

#[test]
fn enter_on_a_window_focuses_it_and_sends_keys_there() {
    let (mut d, log) = running();
    d.keys("x\nenter");
    assert_eq!(take(&log), ["focus ff000001"]);
    assert_eq!(d.title(), "Keys on TV");
}

#[test]
fn on_the_tv_every_key_goes_there_digits_too_and_fn_esc_is_esc() {
    let (mut d, log) = running();
    d.keys("7");
    assert_eq!(d.title(), "Keys on TV");
    take(&log);
    d.keys("a\n4\n8\nfn+esc");
    assert_eq!(
        take(&log),
        [
            "key 30 down",
            "key 30 up",
            "key 5 down",
            "key 5 up",
            "key 9 down",
            "key 9 up",
            "key 1 down",
            "key 1 up",
        ]
    );
    assert_eq!(d.title(), "Keys on TV");
    // Esc goes back, as in every app, and lets go.
    d.keys("esc");
    assert_eq!(d.title(), "Desktop");
    assert_eq!(take(&log), ["release"]);
    // Fn+Enter goes there and back too.
    d.keys("fn+enter");
    assert_eq!(d.title(), "Keys on TV");
    d.keys("fn+enter");
    assert_eq!(d.title(), "Desktop");
}

#[test]
fn close_app_is_the_sdk_s_and_ends_the_session() {
    let (mut d, log) = running();
    d.keys("8");
    assert!(d.menu_open());
    take(&log);
    d.terminate();
    assert!(d.quit());
    assert_eq!(take(&log), ["stop", "finish"]);
}

#[test]
fn modifiers_and_the_os_keys() {
    let (mut d, log) = running();
    d.keys("7");
    take(&log);
    d.keys("ctrl+c");
    let got = take(&log);
    assert_eq!(got.first().map(String::as_str), Some("key 29 down"));
    assert!(got.contains(&"key 46 down".to_string()));
    // Fn is the OS's: Fn+Enter took the press, and nothing else of it went.
    d.keys("fn+enter");
    assert!(
        take(&log)
            .iter()
            .all(|l| !l.contains("464") && !l.contains("389"))
    );
}

#[test]
fn mouse_mode_moves_and_clicks() {
    let (mut d, log) = running();
    d.keys("7\nfn+space");
    assert_eq!(d.title(), "Mouse on TV");
    take(&log);
    d.keys("f\nenter");
    let got = take(&log);
    assert_eq!(got[0], "move 0 -6");
    assert_eq!(&got[1..], ["button 110 down", "button 110 up"]);
    // Esc in mouse mode goes back to typing, not off the TV.
    d.keys("esc");
    assert_eq!(d.title(), "Keys on TV");
}

#[test]
fn chips_open_apps_and_close_a_window() {
    let (mut d, log) = running();
    d.keys("6");
    assert_eq!(take(&log), ["close ff000000"]);
    d.keys("5");
    d.wait(50);
    assert_eq!(d.title(), "Apps");
    d.keys("enter");
    assert_eq!(take(&log), ["launch Terminal"]);
    assert_eq!(d.title(), "Keys on TV");
}

#[test]
fn the_selected_window_floats_and_fills_the_tv() {
    let (mut d, log) = running();
    d.keys("t\nf");
    assert_eq!(take(&log), ["float ff000000", "fullscreen ff000000"]);
    // Through the menu too.
    d.keys("8");
    d.keys("t");
    assert_eq!(take(&log), ["float ff000000"]);
}

#[test]
fn the_tv_clock_ticks_each_minute_only_while_the_session_runs() {
    let (mut d, log) = running();
    take(&log);
    d.wait(61_000);
    assert!(take(&log).contains(&"tick".to_string()));
    let (mut off, log) = drive(Fake::new());
    take(&log);
    off.wait(61_000);
    assert!(!take(&log).contains(&"tick".to_string()));
}

#[test]
fn stop_desktop_on_the_tv_ends_the_session() {
    let fake = Fake::running(&[("foot", "foot")]);
    let stop = fake.stop_asked.clone();
    let (mut d, log) = drive(fake);
    take(&log);
    stop.set(true);
    // Whatever wakes the page next: here the clock.
    d.wait(61_000);
    assert!(take(&log).contains(&"stop".to_string()));
}

#[test]
fn the_tv_hears_where_the_keys_go() {
    let fake = Fake::running(&[("foot", "foot")]);
    let keys = fake.keys_tv.clone();
    let (mut d, _) = drive(fake);
    assert_eq!(keys.get(), Some(false));
    d.keys("7");
    assert_eq!(keys.get(), Some(true));
    d.keys("fn+enter");
    assert_eq!(keys.get(), Some(false));
    assert_eq!(d.lock_asks(), 0);
}

#[test]
fn lock_on_the_tv_locks_the_device() {
    let fake = Fake::running(&[("foot", "foot")]);
    let lock = fake.lock_asked.clone();
    let (mut d, _) = drive(fake);
    lock.set(true);
    d.wait(61_000);
    assert_eq!(d.lock_asks(), 1);
}

#[test]
fn a_password_typed_on_the_tv_goes_to_the_shell_and_a_refusal_comes_back() {
    let mut fake = Fake::running(&[("foot", "foot")]);
    fake.unlock_typed = Some(b"secret".to_vec());
    let (mut d, log) = drive(fake);
    // Taken at the first sync, the start's.
    assert_eq!(d.unlock_asks(), 1);
    take(&log);
    d.unlock_refused(30_000);
    assert_eq!(take(&log), ["refused 30000"]);
}

#[test]
fn going_behind_lets_go_of_the_keys() {
    let (mut d, log) = running();
    d.keys("7\ndown a");
    take(&log);
    d.pause();
    assert_eq!(take(&log), ["release"]);
    d.resume();
    assert_eq!(d.title(), "Desktop");
}

#[test]
fn the_device_lock_locks_the_tv_and_lets_go_of_keys() {
    let (mut d, log) = running();
    d.keys("7\ndown a");
    take(&log);
    d.locked(true);
    assert_eq!(take(&log), ["release", "lock true"]);
    assert_eq!(d.title(), "Desktop");
    d.locked(false);
    assert_eq!(take(&log), ["lock false"]);
}

#[test]
fn the_tv_in_use_holds_the_lock_off() {
    let mut f = Fake::running(&[("foot", "foot")]);
    f.in_use = true;
    let (d, _) = drive(f);
    // Any event syncs it; the start did.
    assert!(d.in_use());
    let (d2, _) = running();
    assert!(!d2.in_use());
}

#[test]
fn sway_takes_the_mouse_from_the_shell_while_it_runs() {
    let (mut d, _) = drive(Fake::new());
    d.listen();
    d.keys("enter");
    let heard = d.heard();
    assert!(heard.contains(&"mouse 1".to_string()), "{heard:?}");
}

#[test]
fn an_idle_page_wakes_for_nothing_but_the_clocks() {
    // The panel's clock and, while a session runs, the TV's: each once a
    // minute.
    let (mut d, _) = running();
    d.wait(100);
    let n = d.idle_wakes(120_000);
    assert!(n <= 5, "{n} wakes");
    let (mut off, _) = drive(Fake::new());
    off.wait(100);
    assert!(off.idle_wakes(120_000) <= 3);
}

#[test]
fn device_apps_open_on_a_panel_and_get_the_keys_as_they_are() {
    let mut f = Fake::running(&[("foot", "foot")]);
    f.device = vec![
        ("settings.desktop".into(), "Settings".into()),
        ("files.desktop".into(), "Files".into()),
    ];
    let (mut d, log) = drive(f);
    d.keys("5");
    d.wait(50);
    // The desktop's own apps first, then the device's.
    let below = APPS.len();
    for _ in 0..below {
        d.keys("x");
    }
    d.keys("enter");
    assert_eq!(take(&log), ["device settings.desktop"]);
    assert_eq!(d.title(), "Keys on TV");
    // Sym and Fn go too, and Fn+Esc as Esc: the app reads the device's
    // own codes.
    d.keys("a\nfn+esc");
    assert_eq!(
        take(&log),
        [
            "panel 30 down",
            "panel 30 up",
            "panel 464 down",
            "panel 1 down",
            "panel 1 up",
            "panel 464 up"
        ]
    );
}

#[test]
fn a_finger_leaves_the_app_list_by_the_bars_back_arrow() {
    let (mut d, _) = running();
    let arrow = |d: &mut Driver| {
        d.hits()
            .into_iter()
            .find(|(_, t)| *t == gh0st_app::Target::Key(1))
            .map(|(r, _)| (r.x + r.w / 2, r.y + r.h / 2))
    };
    assert_eq!(arrow(&mut d), None, "the window list is the first page");
    d.keys("5");
    d.wait(50);
    assert_eq!(d.title(), "Apps");
    let (x, y) = arrow(&mut d).expect("Esc goes back from the apps");
    d.click(x, y);
    assert_eq!(d.title(), "Desktop");
}
