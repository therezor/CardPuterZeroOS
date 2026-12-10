//! Network tools from a page: the password the SDK asks for, lines and the
//! exit code, and each refusal, against the test driver's fake helper.

use gh0st_app::prelude::*;
use gh0st_app::testing::{Driver, FakeNetTools};
use std::cell::RefCell;
use std::rc::Rc;

type Log = Rc<RefCell<Vec<JobEvent>>>;

struct Scan {
    log: Log,
    iface: Option<&'static str>,
    tool: &'static str,
}

impl Page for Scan {
    fn title(&self) -> &str {
        "Scan"
    }
    fn draw(&self, _: &mut Ui) {}
    fn key(&mut self, key: Key, cx: &mut Cx) {
        if key == Key::Enter {
            match self.iface {
                Some(i) => cx.net_tool_on(i, true, &[self.tool, "-w", "cap"]),
                None => cx.net_tool(&[self.tool, "-sn", "10.0.0.0/24"]),
            };
        }
    }
    fn job(&mut self, _: Job, event: JobEvent, _: &mut Cx) {
        self.log.borrow_mut().push(event);
    }
}

fn scan(tool: &'static str) -> (Scan, Log) {
    let log = Log::default();
    (
        Scan {
            log: log.clone(),
            iface: None,
            tool,
        },
        log,
    )
}

fn fake() -> FakeNetTools {
    FakeNetTools::new("1234")
        .tool("nmap", "Host is up\nDone\n", 0)
        .tool("airodump-ng", "CH 6\n", 1)
        .start()
        .expect("fake helper")
}

#[test]
fn the_password_is_asked_once_then_lines_and_the_code() {
    let f = fake();
    let (page, log) = scan("nmap");
    let mut d = Driver::new(page);
    d.net_tools(&f);
    d.keys("enter");
    d.jobs(2000);
    assert_eq!(d.dialog().map(|(_, e)| e.is_some()), Some(false));
    assert!(log.borrow().is_empty());
    d.keys("type 1234\nenter");
    d.jobs(2000);
    assert_eq!(d.dialog(), None);
    assert_eq!(
        *log.borrow(),
        [
            JobEvent::Line("Host is up".into()),
            JobEvent::Line("Done".into()),
            JobEvent::Done(Some(0)),
        ]
    );
    // The helper's grace covers the next run: no dialog.
    d.keys("enter");
    d.jobs(2000);
    assert_eq!(d.dialog(), None);
    assert_eq!(log.borrow().len(), 6);
    let calls = f.calls();
    assert_eq!(
        calls.iter().map(|c| c.password).collect::<Vec<_>>(),
        [false, true, false]
    );
    assert_eq!(calls[0].argv, ["nmap", "-sn", "10.0.0.0/24"]);
}

#[test]
fn a_wrong_password_asks_again_saying_so() {
    let f = fake();
    let (page, log) = scan("nmap");
    let mut d = Driver::new(page);
    d.net_tools(&f);
    d.keys("enter");
    d.jobs(2000);
    d.keys("type 0000\nenter");
    d.jobs(2000);
    assert_eq!(d.dialog().and_then(|(_, e)| e), Some("Wrong password"));
    assert!(log.borrow().is_empty());
    d.keys("type 1234\nenter");
    d.jobs(2000);
    assert_eq!(log.borrow().last(), Some(&JobEvent::Done(Some(0))));
}

#[test]
fn esc_on_the_password_cancels_the_run() {
    let f = fake();
    let (page, log) = scan("nmap");
    let mut d = Driver::new(page);
    d.net_tools(&f);
    d.keys("enter");
    d.jobs(2000);
    d.keys("esc");
    d.jobs(2000);
    assert_eq!(d.dialog(), None);
    assert_eq!(
        *log.borrow(),
        [
            JobEvent::Line("Cancelled".into()),
            JobEvent::Done(Some(210))
        ]
    );
}

#[test]
fn an_interface_and_monitor_mode_reach_the_helper() {
    let f = fake();
    let log = Log::default();
    let mut d = Driver::new(Scan {
        log: log.clone(),
        iface: Some("wlan1"),
        tool: "airodump-ng",
    });
    d.net_tools(&f);
    d.keys("enter");
    d.jobs(2000);
    d.keys("type 1234\nenter");
    d.jobs(2000);
    assert_eq!(
        *log.borrow(),
        [JobEvent::Line("CH 6".into()), JobEvent::Done(Some(1))]
    );
    let c = &f.calls()[1];
    assert_eq!(c.iface.as_deref(), Some("wlan1"));
    assert!(c.monitor);
}

#[test]
fn refusals_are_a_line_and_their_code() {
    // Not on the list, once past the password.
    let f = fake();
    let (page, log) = scan("hydra");
    let mut d = Driver::new(page);
    d.net_tools(&f);
    d.keys("enter");
    d.jobs(2000);
    d.keys("type 1234\nenter");
    d.jobs(2000);
    assert_eq!(log.borrow().last(), Some(&JobEvent::Done(Some(212))));

    // No grant: no password asked.
    let f = FakeNetTools::new("1234")
        .without_grant()
        .start()
        .expect("fake helper");
    let (page, log) = scan("nmap");
    let mut d = Driver::new(page);
    d.net_tools(&f);
    d.keys("enter");
    d.jobs(2000);
    assert_eq!(d.dialog(), None);
    assert_eq!(log.borrow().last(), Some(&JobEvent::Done(Some(211))));

    // No socket at all: Kali isn't installed.
    let gone = fake();
    let (page, log) = scan("nmap");
    let mut d = Driver::new(page);
    d.net_tools(&gone);
    drop(gone);
    d.keys("enter");
    d.jobs(2000);
    assert_eq!(log.borrow().len(), 2);
    assert_eq!(log.borrow()[1], JobEvent::Done(Some(213)));

    // Malformed: said, not sent.
    let f = fake();
    let (page, log) = scan("/bin/sh");
    let mut d = Driver::new(page);
    d.net_tools(&f);
    d.keys("enter");
    d.jobs(2000);
    assert_eq!(
        *log.borrow(),
        [
            JobEvent::Line("\"/bin/sh\" isn't a tool name".into()),
            JobEvent::Done(Some(215)),
        ]
    );
    assert!(f.calls().is_empty());
}

/// Starts a scan, then covers itself with a page that closes on a timer.
struct ScanThenCover(Scan);

struct Closes;

impl Page for Closes {
    fn title(&self) -> &str {
        "Closes"
    }
    fn draw(&self, _: &mut Ui) {}
    fn start(&mut self, cx: &mut Cx) {
        cx.after(500);
    }
    fn timer(&mut self, _: Timer, cx: &mut Cx) {
        cx.back();
    }
}

impl Page for ScanThenCover {
    fn title(&self) -> &str {
        "Scan"
    }
    fn draw(&self, _: &mut Ui) {}
    fn key(&mut self, key: Key, cx: &mut Cx) {
        if key == Key::Enter {
            cx.net_tool(&[self.0.tool, "-sn", "10.0.0.0/24"]);
            cx.push(Closes);
        }
    }
    fn job(&mut self, j: Job, event: JobEvent, cx: &mut Cx) {
        self.0.job(j, event, cx);
    }
}

#[test]
fn a_page_closing_under_the_password_asks_again() {
    let f = fake();
    let (scan, log) = scan("nmap");
    let mut d = Driver::new(ScanThenCover(scan));
    d.net_tools(&f);
    d.keys("enter");
    d.jobs(2000);
    assert_eq!(d.depth(), 2);
    assert!(d.dialog().is_some());
    // The cover closes itself, and the dialog with it.
    d.wait(1000);
    assert_eq!(d.depth(), 1);
    assert!(d.dialog().is_some());
    d.keys("type 1234\nenter");
    d.jobs(2000);
    assert_eq!(log.borrow().last(), Some(&JobEvent::Done(Some(0))));
}
