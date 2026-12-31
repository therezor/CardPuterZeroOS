//! Sites' passwords and the real Secret Service, with no bus.

use gh0st_app::secret::{Keyring, Wire};
use gh0st_app::testing::Driver;
use gh0st_browser::app::Browser;
use gh0st_browser::helper::Source;
use gh0st_browser::proto::Sites;
use gh0st_browser::store::Store;
use gh0st_dbus::Message;
use gh0st_keyringd::secret::{Answer, Ask, Caller, Out, Service};
use gh0st_keyringd::vault::Cost;
use std::cell::RefCell;
use std::os::fd::RawFd;
use std::path::PathBuf;
use std::rc::Rc;

struct Ring {
    svc: Service,
    signals: Vec<Message>,
    serial: u32,
    /// Prompts the user got.
    asked: u32,
    /// They type the keyring's password, or leave.
    opens: bool,
}

struct Local(Rc<RefCell<Ring>>, Caller);

impl Wire for Local {
    fn call(&mut self, mut m: Message) -> Result<Message, String> {
        let mut r = self.0.borrow_mut();
        r.serial += 1;
        m.serial = r.serial;
        m.sender = Some(self.1.bus.clone());
        let reply = r.svc.call(&m, &self.1).ok_or("no reply")?;
        loop {
            let outs = r.svc.drain();
            if outs.is_empty() {
                break;
            }
            for o in outs {
                match o {
                    Out::Ask(Ask::Password { id, .. }) => {
                        r.asked += 1;
                        match r.opens {
                            true => r.svc.password(id, b"pw"),
                            false => r.svc.answer(id, Answer::Deny),
                        }
                    }
                    Out::Ask(Ask::Approve { id, .. }) => r.svc.answer(id, Answer::Once),
                    Out::Signal(s) => r.signals.push(s),
                    _ => {}
                }
            }
        }
        match reply.error_name {
            Some(e) => Err(e),
            None => Ok(reply),
        }
    }

    fn incoming(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.0.borrow_mut().signals)
    }

    fn fd(&self) -> Option<RawFd> {
        None
    }
}

struct World {
    ring: Rc<RefCell<Ring>>,
    dir: PathBuf,
}

impl World {
    fn new(name: &str) -> World {
        let dir = std::env::temp_dir().join(format!("gh0st-logins-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut svc = Service::new(dir.join("login.vault"), Cost::TEST);
        svc.unlock(b"pw", true);
        let ring = Ring {
            svc,
            signals: Vec::new(),
            serial: 0,
            asked: 0,
            opens: true,
        };
        World {
            ring: Rc::new(RefCell::new(ring)),
            dir,
        }
    }

    /// The app on a page, as a new process each time.
    fn on(&self, url: &str) -> Driver {
        let me = Caller {
            bus: ":1.7".into(),
            app: "browser".into(),
            label: "Browser".into(),
            was: None,
        };
        let kr = Keyring::over(Some(Box::new(Local(self.ring.clone(), me))));
        let home = self.dir.join("app");
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        // On a phone's page a tap down from the top finds the first field.
        Store::load(home.clone()).set_site(Sites::Phone, "form.test", true);
        let app = Browser::with(Source::Fake, Some(home), Some(url));
        let mut d = Driver::new(app.keyring(kr));
        d.pump(120);
        d
    }

    /// Signs in on the form by hand, up to the question at the end.
    fn sign_in(&self, name: &str, password: &str) -> Driver {
        let mut d = self.on("https://form.test/");
        d.keys("tab").pump(60).keys("enter").pump(60);
        d.keys(&format!("type {name}\ntab")).pump(60);
        d.keys(&format!("type {password}\nenter")).pump(120);
        d
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn title(d: &Driver) -> Option<String> {
    d.dialog().map(|(t, _)| t.to_string())
}

#[test]
fn a_password_typed_once_is_there_the_next_time() {
    let w = World::new("kept");
    let mut d = w.sign_in("me", "hunter2");
    assert_eq!(d.title(), "news.test");
    assert_eq!(title(&d).as_deref(), Some("Keep this password?"));
    d.keys("enter").pump(60);
    assert_eq!(d.toast(), Some("Kept in your keyring"));
    drop(d);

    // The name is there at once, then the password: Tab, Enter and in.
    let mut d = w.on("https://form.test/");
    d.keys("tab").pump(60).keys("enter").pump(60);
    d.keys("tab").pump(60);
    assert_eq!(d.toast(), Some("From your keyring"));
    d.keys("enter").pump(120);
    assert_eq!(d.title(), "news.test");
    assert_eq!(title(&d), None, "it has this one");
}

#[test]
fn no_is_no_until_the_app_ends() {
    let w = World::new("no");
    let mut d = w.sign_in("me", "hunter2");
    d.keys("esc").pump(60);
    d.keys("6").keys("type https://form.test/\nenter").pump(120);
    d.keys("tab")
        .pump(60)
        .keys("tab")
        .pump(60)
        .keys("enter")
        .pump(60);
    d.keys("type other\nenter").pump(120);
    assert_eq!(d.title(), "news.test");
    assert_eq!(title(&d), None);
}

#[test]
fn another_site_and_plain_http_get_nothing() {
    let w = World::new("sites");
    w.sign_in("me", "hunter2").keys("enter").pump(60);
    for url in ["https://form.other/", "http://form.test/"] {
        let mut d = w.on(url);
        d.keys("tab")
            .pump(60)
            .keys("enter")
            .pump(60)
            .keys("tab")
            .pump(60);
        assert_eq!(d.toast(), None, "{url}");
    }
    let mut d = w.on("http://form.test/");
    d.keys("tab")
        .pump(60)
        .keys("tab")
        .pump(60)
        .keys("enter")
        .pump(60);
    d.keys("type open\nenter").pump(120);
    assert_eq!(title(&d), None, "nor is one sent in the open kept");
}

#[test]
fn a_locked_keyring_asks_for_a_password_and_takes_no() {
    let w = World::new("locked");
    w.sign_in("me", "hunter2").keys("enter").pump(60);
    w.ring.borrow_mut().svc.lock();
    w.ring.borrow_mut().opens = false;
    let mut d = w.on("https://form.test/");
    d.keys("tab").pump(60).keys("enter").pump(60);
    assert_eq!(w.ring.borrow().asked, 0, "a name alone doesn't ask");
    d.keys("tab").pump(60);
    assert_eq!(w.ring.borrow().asked, 1);
    assert_eq!(d.toast(), None);
    drop(d);
    w.ring.borrow_mut().opens = true;
    let mut d = w.on("https://form.test/");
    d.keys("tab")
        .pump(60)
        .keys("tab")
        .pump(60)
        .keys("enter")
        .pump(60);
    assert_eq!(d.toast(), Some("From your keyring"));
}

#[test]
fn a_private_tab_keeps_none() {
    let w = World::new("private");
    let mut d = w.on("https://news.test/");
    d.keys("t\np").pump(60);
    d.keys("type https://form.test/\nenter").pump(120);
    d.keys("tab")
        .pump(60)
        .keys("tab")
        .pump(60)
        .keys("enter")
        .pump(60);
    d.keys("type hunter2\nenter").pump(120);
    assert_eq!(d.title(), "news.test");
    assert_eq!(title(&d), None);
}
