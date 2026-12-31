//! Checks the real `gh0st-webd` against the pages in `tests/pages`:
//!   python3 tests/serve.py &
//!   GH0ST_WEBD=<helper> live [pages|desk|busy|asks|tabs|save|media]
//! Prints each step, and exits 1 at the first that fails.

use gh0st_app::media::Picture;
use gh0st_browser::helper::{Helper, Profile, Source};
use gh0st_browser::proto::{
    AskKind, Cmd, Dir, Event, FieldKind, Got, Look, Media, Place, Sites, Spot,
};
use std::path::Path;
use std::time::{Duration, Instant};

const BASE: &str = "http://127.0.0.1:8000";
const W: i32 = 320;
const H: i32 = 170;

struct Live {
    helper: Helper,
    seen: Vec<Event>,
    text: String,
}

impl Live {
    fn start(dir: &Path) -> Live {
        let profile = Profile {
            dir: dir.to_path_buf(),
            downloads: dir.join("Downloads"),
        };
        let px = (W * H) as usize;
        let mut l = Live {
            helper: Helper::start(&Source::from_env(), px, &profile).expect("it starts"),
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
        // A page as wide as the screen has the simplest places to aim at.
        l.phones(&["127.0.0.1"]);
        l
    }

    fn phones(&self, sites: &[&str]) {
        let all = sites.iter().map(|s| s.to_string()).collect();
        self.send(Cmd::Sites(Sites::Phone, all));
    }

    /// Zooms with the pointer at `at`. Where the screen is then, and where
    /// the pointer is.
    fn look(&mut self, close: bool, at: (i32, i32)) -> ((i32, i32), (i32, i32)) {
        self.send(Cmd::Look {
            close,
            x: at.0,
            y: at.1,
            from: ((at.0 - 53).max(0), (at.1 - 28).max(0)),
        });
        let place = self.wait("zooms", |e| match e {
            Event::At { x, y, close: c, .. } if *c == close => Some((*x, *y)),
            _ => None,
        });
        let point = self.wait("the pointer stays on its place", |e| match e {
            Event::Point(x, y) => Some((*x, *y)),
            _ => None,
        });
        (place, point)
    }

    /// Clicks thing `n` of asks.html.
    fn press(&self, n: i32) {
        self.send(Cmd::Click(n % 3 * 106 + 54, n / 3 * 32 + 18));
    }

    /// The page's next question: its number, text and value.
    fn asked(&mut self, what: &str, want: AskKind) -> (u32, String, String) {
        self.wait(what, |e| match e {
            Event::Ask {
                id,
                kind,
                text,
                value,
                ..
            } if *kind == want => Some((*id, text.clone(), value.clone())),
            _ => None,
        })
    }

    fn answer(&self, id: u32, yes: bool, text: &str, secret: &str) {
        self.send(Cmd::Answer {
            id,
            yes,
            text: text.into(),
            secret: secret.into(),
        });
    }

    fn tab(&self, from: u32, to: u32, private: bool, page: &str) {
        self.send(Cmd::Tab {
            from,
            to,
            private,
            url: format!("{BASE}/{page}"),
        });
    }

    /// A page with this title, and its load done, in either order.
    fn shows(&mut self, what: &str, want: &str) {
        let (mut titled, mut loaded) = (false, false);
        self.wait(what, |e| {
            titled |= matches!(e, Event::Title(t) if t == want);
            loaded |= matches!(e, Event::Load(None));
            (titled && loaded).then_some(())
        });
    }

    fn at(&mut self, what: &str, want: i32) {
        self.wait(what, |e| {
            matches!(e, Event::At { y, .. } if *y == want).then_some(())
        });
    }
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

    /// How many frames come in so long.
    fn frames(&mut self, ms: u64) -> usize {
        let end = Instant::now() + Duration::from_millis(ms);
        let mut n = 0;
        while Instant::now() < end {
            match self.helper.recv() {
                Some(e) => n += usize::from(matches!(e, Event::Frame { .. })),
                None => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        n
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

/// Everything a page can ask, and find, links and downloads.
fn asks(l: &mut Live, dir: &Path) {
    l.open(&format!("{BASE}/asks.html"));
    l.press(0);
    let (id, text, _) = l.asked("a message", AskKind::Alert);
    l.check("says what it says", text == "A <b>note</b>", &text);
    l.answer(id, true, "", "");
    l.title("and the page goes on", "alerted");
    for yes in [true, false] {
        l.press(1);
        let (id, ..) = l.asked("a question", AskKind::Confirm);
        l.answer(id, yes, "", "");
        l.title("hears the answer", &format!("confirm {yes}"));
    }
    l.press(2);
    let (id, _, value) = l.asked("a line to fill", AskKind::Prompt);
    l.check("starts with its own", value == "me", &value);
    l.answer(id, true, "you", "");
    l.title("hears the line", "prompt you");
    l.press(2);
    let (id, ..) = l.asked("again", AskKind::Prompt);
    l.answer(id, false, "", "");
    l.title("or none", "prompt null");
    l.press(9);
    for _ in 0..4 {
        let (id, ..) = l.asked("one of many", AskKind::Alert);
        l.answer(id, true, "", "");
    }
    l.title("the rest are dropped", "many over");

    for pick in [None, Some(3)] {
        l.press(3);
        let mut left = 0;
        let mut items = Vec::new();
        let id = l.wait("a list opens", |e| match e {
            Event::Choice { n, .. } => {
                left = *n;
                None
            }
            Event::Item { id, n, now, text } => {
                items.push((*n, *now, text.clone()));
                left -= 1;
                (left == 0).then_some(*id)
            }
            _ => None,
        });
        let want = [(0, true, "one"), (3, false, "two"), (4, false, "three")];
        let same = items.len() == 3
            && items
                .iter()
                .zip(want)
                .all(|((n, now, t), w)| (*n, *now, t.trim()) == w);
        l.check("with what can be picked", same, &items);
        l.send(Cmd::Pick { id, item: pick });
        l.quiet(200);
    }
    l.press(3);
    l.wait("the pick is set", |e| {
        matches!(e, Event::Item { now: true, text, .. } if text.trim() == "two").then_some(())
    });
    l.send(Cmd::Pick { id: 0, item: None });
    l.open(&format!("{BASE}/asks.html"));

    let mine = dir.join("mine.txt");
    std::fs::write(&mine, "words").unwrap();
    l.press(4);
    let (id, types) = l.wait("it wants a file", |e| match e {
        Event::Upload { id, types, .. } => Some((*id, types.clone())),
        _ => None,
    });
    println!("     of {types:?}");
    l.send(Cmd::Files {
        id,
        paths: vec![mine.to_string_lossy().into_owned()],
    });
    l.title("and reads it", "file mine.txt words");

    for (n, name, len) in [
        (5, "a report.txt", 5000),
        (12, "given.txt", 2),
        (13, "unknown", 3),
    ] {
        l.press(n);
        let (id, text, _) = l.asked("a file to save", AskKind::Save);
        l.check("has its name", text == name, &text);
        let to = dir.join(name);
        l.answer(id, true, &to.to_string_lossy(), "");
        l.wait("it is saved", |e| match e {
            Event::Download { id: i, got } if *i == id => match got {
                Got::Part(_) => None,
                Got::Done => Some(()),
                Got::Failed => panic!("the download failed"),
            },
            _ => None,
        });
        let got = std::fs::metadata(&to).map(|m| m.len()).ok();
        l.check("whole", got == Some(len), got);
    }
    l.press(11);
    let (id, ..) = l.asked("a slow file", AskKind::Save);
    let to = dir.join("slow");
    l.answer(id, true, &to.to_string_lossy(), "");
    l.wait("tells how far it is", |e| {
        matches!(e, Event::Download { got: Got::Part(p), .. } if *p > 2).then_some(())
    });
    l.send(Cmd::Cancel(id));
    l.wait("and stops when told to", |e| {
        matches!(
            e,
            Event::Download {
                got: Got::Failed,
                ..
            }
        )
        .then_some(())
    });
    l.quiet(300);
    let left: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .filter(|n| n.to_string_lossy().contains("slow"))
        .collect();
    l.check("with nothing left behind", left.is_empty(), &left);

    l.press(7);
    l.wait("a mail link says what it is", |e| {
        matches!(e, Event::Other(w) if w == "mailto").then_some(())
    });
    l.press(8);
    let f = l.wait("a date opens for typing", |e| match e {
        Event::Field(f) => Some(f.clone()),
        _ => None,
    });
    l.check("as a date", f.kind == FieldKind::Date, &f);
    l.text();
    l.set(f.id, 1, "2027-1");
    let heard = l.quiet(300);
    l.check("half of one stays here", heard.is_empty(), &heard);
    l.set(f.id, 2, "2027-12-31");
    l.title("a whole one reaches the page", "date 2027-12-31");
    l.send(Cmd::Done(f.id));

    l.send(Cmd::Link(160, 114));
    let to = l.wait("a link's address", |e| match e {
        Event::Link(u) => Some(u.clone()),
        _ => None,
    });
    l.check("is whole", to == format!("{BASE}/two.html"), &to);

    l.press(6);
    let (id, text, _) = l.asked("a site's login", AskKind::Login);
    l.check("says what for", text == "Members only", &text);
    l.answer(id, true, "me", "wrong");
    let (id, ..) = l.asked("a wrong one asks again", AskKind::LoginAgain);
    l.answer(id, true, "me", "pw");
    l.title("the right one lets in", "Members");

    l.open(&format!("{BASE}/index.html"));
    l.send(Cmd::Find("LINK".into()));
    let n = l.wait("a word is found", |e| match e {
        Event::Found(n) => Some(*n),
        _ => None,
    });
    l.check("each time it is there", n >= 3, n);
    l.send(Cmd::FindNext(false));
    l.wait("the one before is the last, far down", |e| {
        matches!(e, Event::At { y, .. } if *y > 300).then_some(())
    });
    l.send(Cmd::Find("zebra".into()));
    l.wait("no zebra", |e| matches!(e, Event::Found(0)).then_some(()));
    l.send(Cmd::Find(String::new()));
}

/// Tabs keep their place and their secrets, past the helper's own end.
fn tabs(mut l: Live, dir: &Path) {
    l.tab(0, 1, false, "kept.html#a");
    l.shows("a tab", "had none none phone");
    l.quiet(300);
    l.send(Cmd::Scroll(0, 700));
    l.at("scrolled", 700);
    l.tab(1, 2, true, "kept.html");
    l.shows("a private one knows nothing of it", "had none none phone");
    l.tab(2, 3, false, "kept.html");
    l.shows("another does", "had n=a n=a phone");
    l.tab(3, 1, false, "kept.html#a");
    l.at("the first is where it was", 700);
    l.quiet(300);
    l.send(Cmd::Open(format!("{BASE}/two.html")));
    l.shows("it goes on", "Two");
    l.send(Cmd::Sleep(1));
    drop(l);

    let mut l = Live::start(dir);
    l.tab(0, 1, false, "two.html");
    l.shows("after a sleep it is there", "Two");
    l.quiet(300);
    l.send(Cmd::Back);
    l.at("with its history, and each place", 700);
    l.send(Cmd::Shut(1));
    l.tab(0, 4, false, "two.html");
    l.title("a closed tab is gone", "Two");
    let kept: Vec<_> = std::fs::read_dir(dir.join("data/tabs"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    l.check("with its file, and no private one", kept == ["3"], &kept);
}

/// What the page at `path` made the server send, by name.
fn asked_for(l: &mut Live, what: &str, path: &str, want: &str) {
    let clip = ["clip.html", "source.html"].contains(&path);
    let of = if clip { "?media" } else { "" };
    let asked = format!("http://localhost:8000/asked{of}");
    // What an earlier run asked for doesn't count.
    l.open(&asked);
    l.open(&format!("http://localhost:8000/{path}"));
    l.send(Cmd::Open(asked));
    let got = l.wait("the server says what was asked", |e| match e {
        Event::Title(t) => t.strip_prefix("asked").map(|t| t.trim().to_string()),
        _ => None,
    });
    l.quiet(200);
    l.check(what, got == want, &got);
}

fn reader(l: &mut Live, what: &str, on: bool, want: Option<bool>) {
    let look = Look {
        dark: true,
        colours: ["#101418", "#e8eaed", "#9aa0a6", "#8ab4f8"].map(String::from),
    };
    l.send(Cmd::Reader(on.then_some(look)));
    l.wait(what, |e| match e {
        Event::Reader(r) if *r == want => Some(()),
        _ => None,
    });
}

/// The processes pages run in: one, and on a computer with memory to
/// spare, ones WebKit keeps for later.
fn page_processes(l: &Live) -> Vec<i32> {
    let top = l.helper.pid().unwrap();
    let all: Vec<_> = gh0st_core::procfs::processes().collect();
    let under = |mut p: i32| {
        while p > 1 {
            if p == top {
                return true;
            }
            p = all.iter().find(|s| s.pid == p).map_or(0, |s| s.ppid);
        }
        false
    };
    let web = |p: i32| {
        let exe = std::fs::read(format!("/proc/{p}/cmdline")).unwrap_or_default();
        exe.split(|b| *b == 0)
            .next()
            .is_some_and(|a| a.ends_with(b"WPEWebProcess"))
    };
    let found = all.iter().map(|s| s.pid);
    found.filter(|p| web(*p) && under(*p)).collect()
}

/// The blocker, Lite, Reader, and a page whose process dies.
fn save(l: &mut Live) {
    let ours = "f.woff2 own.js own.png";
    let blocked = "f.woff2 five.js own.js own.png three.js two.js";
    asked_for(l, "ads stay out, exceptions don't", "ads.html", blocked);
    l.send(Cmd::Sites(Sites::Ads, vec!["localhost".into()]));
    let all = "f.woff2 five.js four.js frame one.js own.js own.png pic.png three.js two.js";
    asked_for(l, "unless the site may have them", "ads.html", all);
    l.send(Cmd::Sites(Sites::Ads, vec![]));
    asked_for(l, "and out again", "ads.html", blocked);

    l.send(Cmd::Sites(Sites::Lite, vec!["localhost".into()]));
    asked_for(l, "Lite asks for the page alone", "ads.html", "");
    l.open("http://127.0.0.1:8000/ads.html");
    l.send(Cmd::Open("http://127.0.0.1:8000/asked".into()));
    l.wait("another site has it all", |e| match e {
        Event::Title(t) => ours.split(' ').all(|w| t.contains(w)).then_some(()),
        _ => None,
    });
    l.send(Cmd::Open("http://127.0.0.1:8000/hop.html".into()));
    l.wait("a page that goes to another site", |e| match e {
        Event::Title(t) => (t == "Hop").then_some(()),
        _ => None,
    });
    l.send(Cmd::Key("Return".into()));
    l.shows("a Lite one, by itself", "No scripts");
    l.send(Cmd::Back);
    l.shows("and back, with scripts", "Hop");
    l.send(Cmd::Sites(Sites::Lite, vec![]));

    let article = format!("{BASE}/article.html");
    l.send(Cmd::Open(article.clone()));
    // Its script adds the last word, each time it runs.
    let titled = "Frogs | The Pond, live";
    l.shows("the whole page", titled);
    l.quiet(300);
    reader(l, "its article alone", true, Some(true));
    l.shows("runs none of its scripts", titled);
    l.quiet(300);
    for (word, n) in [("tadpoles", 2), ("zebra", 0), ("Newts", 0)] {
        l.send(Cmd::Find(word.into()));
        l.wait(&format!("{word}: {n}"), |e| {
            matches!(e, Event::Found(m) if *m == n).then_some(())
        });
    }
    l.send(Cmd::Find(String::new()));
    reader(l, "the page again", false, Some(false));
    l.shows("with its scripts", titled);
    l.quiet(300);
    reader(l, "the article once more", true, Some(true));
    l.shows("as before", titled);
    l.open(&format!("{BASE}/two.html"));
    l.send(Cmd::Back);
    l.shows("back is the whole page", titled);
    l.open(&format!("{BASE}/two.html"));
    reader(l, "a page with no article says so", true, None);

    l.open(&format!("{BASE}/kept.html"));
    l.send(Cmd::Scroll(0, 700));
    l.at("a page scrolled down", 700);
    let run = page_processes(l);
    println!("     {} processes for pages", run.len());
    for p in run {
        // SAFETY: a process this check started.
        unsafe { libc::kill(p, libc::SIGKILL) };
    }
    l.wait("dies, and the helper says so", |e| {
        matches!(e, Event::Crashed { memory: false }).then_some(())
    });
    // WebKit must see that the ones it kept are gone too.
    l.quiet(500);
    l.send(Cmd::Reload);
    l.at("and comes back where it was", 700);
}

/// A video: still until it is played, then with keys of its own.
fn media(l: &mut Live) {
    let clip = |has, plays| Event::Media { has, plays };
    asked_for(l, "nothing of it loads by itself", "clip.html", "");
    l.send(Cmd::Open("http://localhost:8000/clip.html".into()));
    l.wait("a page with a video says so", |e| {
        (*e == clip(true, false)).then_some(())
    });
    l.quiet(800);
    l.send(Cmd::Media(Media::Play));
    l.wait("it plays when told", |e| {
        (*e == clip(true, true)).then_some(())
    });
    let n = l.frames(1500);
    l.check("and moves", n > 5, n);
    l.send(Cmd::Media(Media::Full));
    l.wait("fills the screen", |e| {
        (*e == Event::Full(true)).then_some(())
    });
    let n = l.frames(1000);
    l.check("and moves there", n > 3, n);
    l.send(Cmd::Media(Media::Full));
    l.wait("and no longer", |e| {
        (*e == Event::Full(false)).then_some(())
    });
    l.send(Cmd::Media(Media::Play));
    l.wait("it waits", |e| (*e == clip(true, false)).then_some(()));
    // The page's own controls fade first.
    l.quiet(1000);
    let n = l.frames(1000);
    l.check("and draws no more", n == 0, n);
    l.send(Cmd::Media(Media::Seek(-10)));
    l.title("goes back to its start", "at 0");
    l.send(Cmd::Media(Media::Seek(2)));
    l.title("and on", "at 2");
    l.send(Cmd::Media(Media::File));
    let url = l.wait("its file has an address", |e| match e {
        Event::Clip(u) => Some(u.clone()),
        _ => None,
    });
    l.send(Cmd::Save(url));
    let (id, name, _) = l.asked("which can be saved", AskKind::Save);
    l.check("by its name", name == "clip.mp4", &name);
    l.answer(id, false, "", "");

    asked_for(l, "nor of one named by a <source>", "source.html", "");
    l.send(Cmd::Open("http://localhost:8000/source.html".into()));
    l.wait("which is a video too", |e| {
        (*e == clip(true, false)).then_some(())
    });
    l.quiet(800);
    l.send(Cmd::Media(Media::Play));
    l.wait("and plays when told", |e| {
        (*e == clip(true, true)).then_some(())
    });
    let n = l.frames(1500);
    l.check("and moves too", n > 5, n);
}

fn main() {
    let dir = std::env::temp_dir().join(format!("gh0st-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut l = Live::start(&dir);
    match std::env::args().nth(1).as_deref() {
        Some("asks") => asks(&mut l, &dir),
        Some("tabs") => tabs(l, &dir),
        Some("save") => save(&mut l),
        Some("media") => media(&mut l),
        Some("desk") => desk(&mut l),
        Some("busy") => busy(&mut l),
        _ => pages(&mut l),
    }
    let _ = std::fs::remove_dir_all(&dir);
    println!("all good");
}

/// Where the page is, by the last that was said.
fn last_at(e: &[Event]) -> Option<i32> {
    e.iter().rev().find_map(|e| match e {
        Event::At { y, .. } => Some(*y),
        _ => None,
    })
}

/// A page too busy to scroll has its last picture moved on without it.
fn busy(l: &mut Live) {
    // The band at the top of the screen, and whether the foot is painted.
    fn bands(l: &mut Live, what: &str, top: i32) -> bool {
        let mut px = Picture::default();
        let mut got = Vec::new();
        for _ in 0..40 {
            for e in std::iter::from_fn(|| l.helper.recv()).collect::<Vec<_>>() {
                if let Event::Frame { slot, seq } = e {
                    px.read_into(l.helper.ring(), slot, seq);
                    let band = |y: i32| i32::from(px.px[(y * W + 9) as usize] >> 12);
                    got.push((band(2), band(H - 2)));
                }
            }
            if let Some(&(a, b)) = got.last()
                && a == top
            {
                println!("ok   {what}");
                return b == top + 4;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        println!("FAIL {what}\n     saw bands {got:?}");
        std::process::exit(1);
    }
    l.open(&format!("{BASE}/busy.html"));
    l.send(Cmd::Scroll(0, 80));
    let whole = bands(l, "two bands on", 2);
    l.check("a page at rest is painted whole", whole, "");
    l.send(Cmd::End(false));
    bands(l, "back at the top", 0);
    l.send(Cmd::Click(100, 10));
    l.title("the page is about to be busy", "band 0");
    l.quiet(250);
    l.send(Cmd::Scroll(0, 40));
    let whole = bands(l, "one on while the page is busy", 1);
    l.check("which has not painted it", !whole, "");
    l.send(Cmd::Scroll(0, 40));
    let whole = bands(l, "and on, as soon as it is asked", 2);
    l.check("with what isn't painted yet left plain", !whole, "");
    l.send(Cmd::Scroll(0, -40));
    bands(l, "and back", 1);
    l.at("the page says so too", 40);
    l.send(Cmd::Click(100, 10));
    l.title("a click lands on what is seen", "band 1");
    l.quiet(300);
    l.send(Cmd::Scroll(0, 40));
    let whole = bands(l, "two on", 2);
    l.check("then it is painted whole", whole, "");
    l.send(Cmd::End(false));
    bands(l, "at the top again", 0);
    l.send(Cmd::Click(100, 10));
    l.title("the page will be busy again", "band 0");
    l.quiet(250);
    for _ in 0..30 {
        l.send(Cmd::Glide(0, 20));
        std::thread::sleep(Duration::from_millis(20));
    }
    let whole = bands(l, "a held key goes on to half a screen", 2);
    l.check("and waits there", !whole, "");
    let far = last_at(&l.quiet(1500));
    l.check(
        "no further than was seen",
        far.is_some_and(|y| y < 130),
        far,
    );
    l.send(Cmd::End(false));
    bands(l, "at the top once more", 0);
    l.send(Cmd::Click(100, 50));
    l.title("the page answers again", "band 1");
    l.send(Cmd::Click(100, 10));
    l.title("busy a last time", "band 0");
    l.quiet(250);
    for _ in 0..3 {
        l.send(Cmd::Scroll(0, 120));
    }
    let whole = bands(l, "taps show half a screen on", 2);
    l.check("with the rest to come", !whole, "");
    let far = last_at(&l.quiet(1800));
    l.check("and all count", far == Some(360), far);
}

/// A page laid out as on a computer: whole, close up and across.
fn desk(l: &mut Live) {
    l.phones(&[]);
    let page = format!("{BASE}/index.html");
    l.send(Cmd::Open(page.clone()));
    l.wait("a page is wide by itself", |e| {
        matches!(e, Event::Desktop(true)).then_some(())
    });
    l.wait("and loads", |e| {
        matches!(e, Event::Load(None)).then_some(())
    });
    l.quiet(500);
    let (_, small) = l.jump(Dir::Down, (0, 0)).expect("a link");
    l.check(
        "a link is a third as tall",
        (3..12).contains(&small.h),
        small,
    );
    let on = middle(small);
    let ((x, y), at) = l.look(true, on);
    l.check(
        "on the page it is the same place",
        (at.0 + x - on.0 * 3).abs() <= 3 && (at.1 + y - on.1 * 3).abs() <= 3,
        (at, (x, y)),
    );
    l.look(false, at);
    // Around the end of its line, the close-up moves to the line's start.
    let (_, first) = l.jump(Dir::Down, on).expect("the line's first link");
    let (_, end) = l.jump(Dir::Right, middle(first)).expect("its second");
    let ((x, _), at) = l.look(true, middle(end));
    let lined = |e: &Event| {
        matches!(
            e,
            Event::At {
                x: 0,
                close: true,
                ..
            }
        )
    };
    let after = l.quiet(600);
    let ok = x > 0 && after.iter().any(lined);
    l.check("lined up with its text", ok, (x, &after));
    let at = (at.0 + x, at.1);
    let (_, big) = l.jump(Dir::Down, (at.0, at.1 - 20)).expect("a link");
    l.check("a link has its own size", big.h > small.h * 2, big);
    l.send(Cmd::Scroll(100, 0));
    l.wait("it goes across", |e| {
        matches!(e, Event::At { x, max_x, .. } if *x == 100 && *max_x == 2 * W).then_some(())
    });
    l.send(Cmd::End(true));
    l.wait("and to the foot", |e| {
        matches!(e, Event::At { y, max, .. } if *y >= max - 1 && *max >= 2 * H).then_some(())
    });
    let ((x, _), _) = l.look(false, (10, 10));
    l.check("whole again", x == 0, x);
    l.send(Cmd::End(false));
    l.quiet(300);
    l.send(Cmd::Find("in shadow".into()));
    l.wait("Find goes close to what it found", |e| {
        matches!(e, Event::At { close: true, .. }).then_some(())
    });
    l.wait("with the pointer on it", |e| {
        matches!(e, Event::Point(x, y) if (0..W).contains(x) && (0..H).contains(y)).then_some(())
    });
    l.send(Cmd::Find(String::new()));
    l.look(false, (10, 10));
    l.send(Cmd::End(false));
    l.quiet(300);
    // A field clicked in the whole page comes close, above the app's own.
    let mut at = (0, 0);
    let field = loop {
        let Some((spot, p)) = l.jump(Dir::Down, at) else {
            break None;
        };
        at = middle(p);
        if spot == Spot::Field {
            break Some(at);
        }
    };
    let at = field.expect("a field on the page");
    l.send(Cmd::Click(at.0, at.1));
    let f = l.wait("a field opens", |e| match e {
        Event::Field(f) => Some(f.clone()),
        _ => None,
    });
    l.check(
        "where it can be seen",
        f.at.x >= 0 && f.at.y >= 0 && f.at.y + f.at.h <= 104,
        f.at,
    );
    l.send(Cmd::Done(f.id));
    l.open(&page);
    l.send(Cmd::Wrap(false));
    l.wait("text can be as wide as the page", |e| {
        matches!(e, Event::Frame { .. }).then_some(())
    });
    l.phones(&["127.0.0.1"]);
    l.send(Cmd::Reload);
    l.wait("a site can be as on a phone", |e| {
        matches!(e, Event::Desktop(false)).then_some(())
    });
    l.phones(&[]);
    l.send(Cmd::Phones(true));
    l.send(Cmd::Reload);
    l.wait("and every site", |e| {
        matches!(e, Event::Desktop(false)).then_some(())
    });
    l.send(Cmd::Sites(Sites::Wide, vec!["127.0.0.1".into()]));
    l.send(Cmd::Reload);
    l.wait("but for one", |e| {
        matches!(e, Event::Desktop(true)).then_some(())
    });
}

fn pages(l: &mut Live) {
    let base = BASE;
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
    l.check("of no sign-in form", mail.login.is_none(), &mail);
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

    l.open(&page);
    for (by, y) in [(40, 40), (60, 100), (-30, 70)] {
        l.send(Cmd::Scroll(0, by));
        l.at("scrolls as far as told", y);
    }
    // The end, a frame there, back.
    l.send(Cmd::End(true));
    l.wait("the end of the page", |e| {
        matches!(e, Event::At { y, max, .. } if *y >= max - 1 && *max > 0).then_some(())
    });
    l.open(&format!("{base}/signin.html"));
    let id = l.field("User");
    l.set(id, 1, "me");
    l.send(Cmd::Next(id));
    let f = l.wait("a password's field", |e| match e {
        Event::Field(f) => Some(f.clone()),
        _ => None,
    });
    l.check(
        "knows the name",
        f.kind == FieldKind::Password && f.login.as_deref() == Some("me"),
        &f,
    );
    l.text();
    l.send(Cmd::Next(f.id));
    let f = l.wait("a new password's", |e| match e {
        Event::Field(f) => Some(f.clone()),
        _ => None,
    });
    l.check("looks for none", f.login.is_none(), &f);
    l.send(Cmd::Done(f.id));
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
}
