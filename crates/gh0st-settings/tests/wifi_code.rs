//! Settings over an app that read a Wi-Fi code, with a pretend nmcli and
//! NetworkManager.

use gh0st_app::testing::Driver;
use gh0st_core::wifi_code::{self, Code, Security};
use gh0st_settings::app::Settings;
use gh0st_settings::join::Joining;
use gh0st_settings::nm::Store;
use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, PoisonError};

mod common;

const HOME: &str = "WIFI:T:WPA;S:Home;P:password1;;";

#[derive(Default)]
struct Saved {
    known: Vec<String>,
    /// Name, password, security, and whether it is saved at once.
    added: Vec<(String, String, Security, bool)>,
    kept: Vec<String>,
    removed: Vec<String>,
    refuse: bool,
    /// It joins, but can't be saved.
    full: bool,
}

struct Fake(Rc<RefCell<Saved>>);

impl Store for Fake {
    fn known(&mut self, _: &str) -> Result<Vec<String>, String> {
        Ok(self.0.borrow().known.clone())
    }
    fn add(&mut self, c: &Code, keep: bool) -> Result<String, String> {
        let mut s = self.0.borrow_mut();
        if s.refuse {
            return Err("Not allowed".into());
        }
        s.added
            .push((c.ssid.clone(), c.password.clone(), c.security, keep));
        Ok("/new".into())
    }
    fn keep(&mut self, path: &str) -> Result<(), String> {
        let mut s = self.0.borrow_mut();
        if s.full {
            return Err("No space left".into());
        }
        s.kept.push(path.into());
        Ok(())
    }
    fn remove(&mut self, path: &str) -> Result<(), String> {
        self.0.borrow_mut().removed.push(path.into());
        Ok(())
    }
}

struct Rig {
    d: Driver,
    saved: Rc<RefCell<Saved>>,
    /// How often the portal heard that the code was used.
    used: Rc<Cell<u32>>,
    dir: PathBuf,
    /// The SDK reaps every child of the process, and nmcli is on the one
    /// PATH: a test at a time.
    _alone: MutexGuard<'static, ()>,
}

#[test]
fn the_question_says_what_the_code_holds() {
    let ask = |code: &str, saved: Saved| {
        let store = Box::new(Fake(Rc::new(RefCell::new(saved))));
        Joining::with(wifi_code::parse(code).unwrap(), store).question()
    };
    let (title, line) = ask(HOME, known("/old"));
    assert_eq!(title, "Join \u{201c}Home\u{201d}?");
    assert!(line.contains("WPA2") && line.contains("replaces"), "{line}");
    assert!(!line.contains("password1"));
    let (_, line) = ask("WIFI:S:Cafe;;", Saved::default());
    assert!(line.contains("not encrypted"), "{line}");
    let (_, line) = ask("WIFI:T:SAE;S:a;P:x;H:true;;", Saved::default());
    assert!(line.contains("WPA3") && line.contains("hidden"), "{line}");
    // A name can't pose as another on the screen.
    let (title, _) = ask("WIFI:S:a\u{202e}b;;", Saved::default());
    assert!(title.contains("a\u{fffd}b"), "{title}");
    let (title, line) = ask(
        "WIFI:S:A network name of 32 characters!;;",
        Saved::default(),
    );
    assert_eq!(title, "Join this network?");
    assert!(line.contains("of 32 characters!"), "{line}");
}

/// Settings asking about `code`. `list` is what nmcli sees, `up` the shell
/// line that joins.
fn rig(code: &str, list: &str, up: &str, saved: Saved) -> Rig {
    let mut r = fresh(code, list, up, saved);
    r.d.jobs(5000).wait(700);
    r
}

/// As [`rig`], with the question just up: Enter doesn't count yet.
fn fresh(code: &str, list: &str, up: &str, saved: Saved) -> Rig {
    static ALONE: Mutex<()> = Mutex::new(());
    let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    common::stub_tools();
    let dir = std::env::temp_dir().join(format!("gh0st-settings-code-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let nmcli = dir.join("nmcli");
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{}'\ncase \"$*\" in\n*'WIFI radio'*) echo enabled;;\n\
         *'wifi list'*) cat <<'X'\n{list}\nX\n;;\n*'connection up'*) {up};;\nesac\n",
        dir.join("log").display()
    );
    std::fs::write(&nmcli, script).unwrap();
    std::fs::set_permissions(&nmcli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var("PATH").unwrap();
    if !path.starts_with(dir.to_str().unwrap()) {
        // SAFETY: the tests here take turns, and nothing else in this
        // process reads the environment meanwhile.
        unsafe { std::env::set_var("PATH", format!("{}:{path}", dir.display())) };
    }
    let saved = Rc::new(RefCell::new(saved));
    let used = Rc::new(Cell::new(0));
    let join = Joining::with(
        wifi_code::parse(code).unwrap(),
        Box::new(Fake(saved.clone())),
    );
    let told = used.clone();
    let done = Box::new(move || told.set(told.get() + 1));
    let d = Driver::new(Settings::for_code(join, "Camera".into(), done));
    Rig {
        d,
        saved,
        used,
        dir,
        _alone: alone,
    }
}

fn known(path: &str) -> Saved {
    Saved {
        known: vec![path.into()],
        ..Saved::default()
    }
}

impl Rig {
    /// The title of the dialog that asks.
    fn asked(&self) -> String {
        self.d.dialog().unwrap_or_default().0.to_string()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("log")).unwrap_or_default()
    }

    fn toast(&self) -> &str {
        self.d.toast().unwrap_or_default()
    }

    fn shot(&mut self, name: &str) {
        assert!(self.d.lint().is_empty(), "{name}: {:?}", self.d.lint());
        if let Some(dir) = std::env::var_os("SHOTS") {
            self.d
                .save(&PathBuf::from(dir).join(format!("{name}.png")))
                .unwrap();
        }
    }
}

#[test]
fn a_code_joins_and_its_old_profile_goes() {
    let mut r = rig(HOME, " :70:WPA2:Home", "true", known("/old"));
    assert!(r.asked().contains("Home"), "{}", r.asked());
    r.shot("join");
    assert!(r.saved.borrow().added.is_empty(), "not before the yes");
    assert!(!r.log().contains("radio wifi on"), "nor the radio");
    r.d.keys("enter").jobs(5000);
    assert_eq!(r.toast(), "Connected to Home");
    r.shot("connected");
    {
        let s = r.saved.borrow();
        let want = ("Home".into(), "password1".into(), Security::Wpa, false);
        assert_eq!(s.added, [want]);
        assert_eq!(s.kept, ["/new"]);
        assert_eq!(s.removed, ["/old"]);
    }
    assert!(r.log().contains("connection up path /new"), "{}", r.log());
    assert!(!r.log().contains("password1"), "never on a command line");
    assert_eq!(r.used.get(), 1);
    assert!(!r.d.quit(), "the result can be read");
    r.d.wait(2000);
    assert!(r.d.quit(), "then the app that asked is back");
    assert_eq!(r.saved.borrow().removed, ["/old"], "the new one stays");
}

#[test]
fn a_wrong_password_keeps_the_old_profile_and_can_be_tried_again() {
    let up = "echo 'Error: Connection activation failed: Secrets were required'; exit 4";
    let mut r = rig(HOME, " :70:WPA2:Home", up, known("/old"));
    r.d.keys("enter").jobs(5000);
    assert!(r.asked().contains("Couldn't join"), "{}", r.asked());
    r.shot("wrong");
    assert_eq!(r.saved.borrow().removed, ["/new"]);
    assert_eq!(r.used.get(), 0);
    r.d.keys("enter").jobs(5000);
    assert_eq!(r.saved.borrow().added.len(), 2);
    r.d.keys("esc");
    assert!(r.d.quit());
    let s = r.saved.borrow();
    assert_eq!(s.removed, ["/new", "/new"]);
    assert!(s.kept.is_empty(), "an untried one never reaches the disk");
}

#[test]
fn an_enter_meant_for_the_app_below_joins_nothing() {
    let mut r = fresh(HOME, " :70:WPA2:Home", "true", Saved::default());
    r.d.keys("enter");
    assert!(r.asked().contains("Home"), "asked again");
    r.d.jobs(5000).wait(700);
    assert!(r.saved.borrow().added.is_empty());
    r.d.keys("enter").jobs(5000);
    assert_eq!(r.saved.borrow().added.len(), 1);
}

#[test]
fn one_that_joins_but_is_not_saved_keeps_the_old_one() {
    let full = Saved {
        full: true,
        ..known("/old")
    };
    let mut r = rig(HOME, " :70:WPA2:Home", "true", full);
    r.d.keys("enter").jobs(5000);
    assert!(r.toast().contains("not saved"), "{}", r.toast());
    assert!(r.saved.borrow().removed.is_empty());
}

#[test]
fn a_network_out_of_range_is_saved_for_later() {
    let mut r = rig(HOME, " :70:WPA2:Other", "true", known("/old"));
    r.d.keys("enter").jobs(5000);
    assert!(r.asked().contains("isn't in range"), "{}", r.asked());
    r.shot("away");
    r.d.keys("enter").jobs(2000);
    assert_eq!(r.toast(), "Saved Home");
    assert!(r.saved.borrow().added[0].3, "joins by itself");
    assert!(r.saved.borrow().removed.is_empty(), "the old one may work");
    assert!(!r.log().contains("connection up"));
    assert_eq!(r.used.get(), 1);
}

#[test]
fn no_saves_nothing_and_goes_back() {
    let mut r = rig(HOME, " :70:WPA2:Home", "true", Saved::default());
    r.d.keys("esc");
    assert!(r.d.quit());
    assert!(r.saved.borrow().added.is_empty());
    assert_eq!(r.used.get(), 0);
}

#[test]
fn security_follows_the_network_and_hidden_ones_are_not_looked_for() {
    let mut r = rig(HOME, " :70:WPA3:Home", "true", Saved::default());
    r.d.keys("enter").jobs(5000);
    assert_eq!(r.saved.borrow().added[0].2, Security::Sae);
    drop(r);
    let code = "WIFI:T:WPA;S:Attic;P:password1;H:true;;";
    let mut r = rig(code, "", "true", Saved::default());
    r.d.keys("enter").jobs(5000);
    assert_eq!(r.toast(), "Connected to Attic");
    drop(r);
    let mut r = rig(HOME, "*:70:WPA2:Home", "true", Saved::default());
    r.d.keys("enter").jobs(5000);
    assert_eq!(r.toast(), "Already on Home");
    assert!(r.saved.borrow().added.is_empty());
}

#[test]
fn a_refusal_is_told() {
    let refuse = Saved {
        refuse: true,
        ..Saved::default()
    };
    let mut r = rig("WIFI:S:Cafe;;", " :70::Cafe", "true", refuse);
    r.shot("open");
    r.d.keys("enter").jobs(5000);
    assert!(r.asked().contains("Couldn't join"), "{}", r.asked());
    r.shot("refused");
}

#[test]
fn a_long_name_and_every_note_fit() {
    let code = "WIFI:T:WPA;S:A network name of 32 characters!;P:password1;H:true;;";
    let mut r = rig(code, "", "true", known("/old"));
    r.shot("long");
}
