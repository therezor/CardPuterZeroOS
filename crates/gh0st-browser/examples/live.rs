//! Checks the real `gh0st-webd` against the pages in `tests/pages`:
//!   GH0ST_WEBD=<helper> live http://127.0.0.1:8000
//! The pages must also be served on the next port up, for a frame from
//! another site. Prints each step, and exits 1 at the first that fails.

use gh0st_browser::helper::{Helper, Source};
use gh0st_browser::proto::{Cmd, Dir, Event, FieldKind, Place, Spot};
use std::time::{Duration, Instant};

const W: i32 = 320;
const H: i32 = 170;

struct Live {
    helper: Helper,
    seen: Vec<Event>,
    text: String,
}

impl Live {
    /// Waits for the first event `want` takes; the ones before it are kept
    /// in `seen`.
    fn wait<T>(&mut self, what: &str, mut want: impl FnMut(&Event) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(15);
        self.seen.clear();
        while Instant::now() < end {
            if let Some(e) = self.helper.recv() {
                let hit = want(&e);
                self.seen.push(e);
                if let Some(t) = hit {
                    println!("ok   {what}");
                    return t;
                }
                continue;
            }
            if self.helper.closed() {
                break;
            }
            let mut p = libc::pollfd {
                fd: self.helper.fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one pollfd that lives through the call.
            unsafe { libc::poll(&mut p, 1, 100) };
        }
        println!("FAIL {what}\n     heard {:?}", self.seen);
        std::process::exit(1);
    }

    /// What comes within `ms`, frames aside.
    fn quiet(&mut self, ms: u64) -> Vec<Event> {
        let end = Instant::now() + Duration::from_millis(ms);
        let mut out = Vec::new();
        while Instant::now() < end {
            match self.helper.recv() {
                Some(Event::Frame { .. }) => {}
                Some(e) => out.push(e),
                None => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        out
    }

    fn check(&self, what: &str, ok: bool, got: impl std::fmt::Debug) {
        println!("{} {what}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            println!("     got {got:?}");
            std::process::exit(1);
        }
    }

    fn send(&self, c: Cmd) {
        self.helper.send(&c);
    }

    fn open(&mut self, url: &str) {
        self.send(Cmd::Open(url.into()));
        self.wait(&format!("opens {url}"), |e| {
            matches!(e, Event::Load(None)).then_some(())
        });
        // What the page does by itself just after.
        self.quiet(500);
        self.send(Cmd::End(false));
        self.quiet(200);
    }

    fn title(&mut self, what: &str, want: &str) {
        self.wait(what, |e| {
            matches!(e, Event::Title(t) if t == want).then_some(())
        });
    }

    fn jump(&mut self, d: Dir, from: (i32, i32)) -> Option<(Spot, Place)> {
        self.send(Cmd::Jump(d, from.0, from.1));
        self.wait(&format!("jumps {}", d.word()), |e| match e {
            Event::Spot(s) => Some(*s),
            _ => None,
        })
    }

    /// Jumps on until a field answers to `label` when clicked.
    fn field(&mut self, label: &str) -> u32 {
        let mut at = (W / 2, 0);
        for _ in 0..30 {
            let Some((spot, p)) = self.jump(Dir::Down, at) else {
                break;
            };
            at = middle(p);
            if spot != Spot::Field {
                continue;
            }
            println!("     a field at {p:?}");
            self.send(Cmd::Click(at.0, at.1));
            let f = self.wait("a clicked field opens", |e| match e {
                Event::Field(f) => Some(f.clone()),
                _ => None,
            });
            println!("     {:?} {:?} at {:?} from {at:?}", f.label, f.kind, f.at);
            let v = self.text();
            at = middle(f.at);
            if f.label == label {
                self.text = v;
                return f.id;
            }
            self.send(Cmd::Done(f.id));
            self.quiet(100);
        }
        println!("FAIL no field says {label}");
        std::process::exit(1);
    }

    fn text(&mut self) -> String {
        let mut all = String::new();
        self.wait("a field has its text", |e| match e {
            Event::Value { more, text, .. } => {
                all.push_str(text);
                (!more).then_some(())
            }
            _ => None,
        });
        all
    }

    fn set(&self, id: u32, rev: u32, text: &str) {
        self.send(Cmd::Set {
            id,
            rev,
            text: text.into(),
        });
    }
}

fn middle(p: Place) -> (i32, i32) {
    (p.x + p.w / 2, p.y + p.h / 2)
}

fn main() {
    let base = std::env::args().nth(1).unwrap_or_default();
    let helper = Helper::start(&Source::from_env(), (W * H) as usize).expect("the helper starts");
    let mut l = Live {
        helper,
        seen: Vec::new(),
        text: String::new(),
    };
    l.send(Cmd::Hello {
        w: W as u16,
        h: H as u16,
        room: 104,
    });
    let engine = l.wait("the helper answers", |e| match e {
        Event::Hello { engine, .. } => Some(engine.clone()),
        _ => None,
    });
    println!("     {engine}");
    let page = format!("{base}/index.html");

    l.send(Cmd::Open(page.clone()));
    let (mut painted, mut loaded) = (false, false);
    l.wait("a page paints and loads", |e| {
        painted |= matches!(e, Event::Frame { .. });
        loaded |= matches!(e, Event::Load(None));
        (painted && loaded).then_some(())
    });
    let own = l.quiet(700);
    let opened = own.iter().any(|e| matches!(e, Event::Field(_)));
    l.check("a field the page focuses stays shut", !opened, &own);

    l.open(&page);
    // Links: over the text, past the covered one, into a shadow root.
    let (spot, first) = l.jump(Dir::Down, (W / 2, 30)).expect("a link");
    l.check("the first link", spot == Spot::Link, spot);
    let (_, second) = l.jump(Dir::Right, middle(first)).expect("a link");
    l.check(
        "the next one on its line",
        second.x > first.x && (second.y - first.y).abs() < 4,
        second,
    );
    let (spot, shadow) = l.jump(Dir::Down, middle(first)).expect("a link");
    l.check(
        "past a covered link, into a shadow root",
        spot == Spot::Link && shadow.y > first.y + 40,
        (spot, shadow),
    );
    let (spot, button) = l.jump(Dir::Left, middle(shadow)).expect("a button");
    l.check("past a hidden link", spot == Spot::Button, spot);
    let at = middle(button);
    l.send(Cmd::Click(at.0, at.1));
    l.title("a button clicks", "button");

    // Typing.
    let id = l.field("Name");
    l.set(id, 1, "a");
    l.title("a letter reaches the page's script", "name=a");
    l.set(id, 2, "añ😀 b");
    l.title("any letter does", "name=añ😀 b");
    l.set(id, 3, "ab");
    l.title("deleting does", "name=ab");
    l.send(Cmd::Next(id));
    let mail = l.wait("Tab opens the next field", |e| match e {
        Event::Field(f) => Some(f.clone()),
        _ => None,
    });
    l.check(
        "and it is Mail",
        mail.label == "Mail" && mail.kind == FieldKind::Email,
        &mail,
    );
    l.set(mail.id, 1, "me@x.org");
    l.title("an email field takes text", "mail=me@x.org");
    l.send(Cmd::Done(mail.id));

    l.open(&page);
    let id = l.field("Card number");
    l.set(id, 1, "41111");
    let v = l.wait("the page's own changes come back", |e| match e {
        Event::Value { rev, text, .. } => Some((*rev, text.clone())),
        _ => None,
    });
    l.check("with its spaces", v == (1, "4111 1".into()), &v);
    l.send(Cmd::Done(id));

    l.open(&page);
    let id = l.field("Search here");
    l.set(id, 1, "one two");
    l.send(Cmd::Go(id));
    l.title("Enter sends a form with its text", "sent one two");

    l.open(&page);
    let id = l.field("Comment");
    l.check("a long field's text", l.text == "one\ntwo", &l.text);
    l.set(id, 1, "one\ntwo\nthree");
    l.title("lines go in", "long=\"one\\ntwo\\nthree\"");
    l.send(Cmd::Done(id));

    l.open(&page);
    let id = l.field("Rich text");
    l.set(id, 1, "richer");
    l.title("an editor in the page takes text", "rich=\"richer\"");
    l.send(Cmd::Done(id));

    // The end, a frame there, desktop pages, back.
    l.send(Cmd::End(true));
    l.wait("the end of the page", |e| {
        matches!(e, Event::At { y, max } if *y >= max - 1 && *max > 0).then_some(())
    });
    l.open(&format!("{base}/framed.html"));
    l.send(Cmd::Click(60, 60));
    let f = l.wait("a field in another site's frame opens", |e| match e {
        Event::Field(f) => Some(f.clone()),
        _ => None,
    });
    l.check("at the click", f.at.x == 60 && f.at.y == 60, f.at);
    l.text();
    l.set(f.id, 1, "4 2");
    l.send(Cmd::Go(f.id));
    // It writes to the page around it.
    l.title("and takes text", "frame=4 2");
    l.open(&page);
    l.send(Cmd::Desktop(true));
    l.wait("a desktop page loads", |e| {
        matches!(e, Event::Load(None)).then_some(())
    });
    l.quiet(500);
    l.send(Cmd::End(false));
    l.quiet(200);
    let (_, small) = l.jump(Dir::Down, (0, 10)).expect("a link");
    l.check(
        "a link is a third as tall",
        small.h > 2 && small.h < first.h * 2 / 3,
        small,
    );
    l.send(Cmd::Look(Some(middle(small))));
    l.wait("close up", |e| {
        matches!(e, Event::Frame { .. }).then_some(())
    });
    l.send(Cmd::Desktop(false));
    l.wait("a phone page again", |e| {
        matches!(e, Event::Load(None)).then_some(())
    });
    l.open(&format!("{base}/two.html"));
    l.send(Cmd::Back);
    l.title("back", "Check page");
    l.send(Cmd::Open("http://127.0.0.1:1/".into()));
    l.wait("a refused site says so", |e| {
        matches!(e, Event::Fail(..)).then_some(())
    });
    let mut idle = 0;
    l.open(&page);
    l.quiet(1000);
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        match l.helper.recv() {
            Some(Event::Frame { .. }) => idle += 1,
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    l.check("a still page paints nothing", idle == 0, idle);
    println!("all good");
}
