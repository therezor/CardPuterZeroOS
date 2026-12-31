//! A stand-in for `gh0st-webd`: the real protocol and ring over pages it
//! makes up. Tests, mockups and `--sim` runs use it, so a host needs no
//! WebKit. What an address shows comes from its host: `form` has fields,
//! `offline`, `nowhere` and `unsafe` fail, `heavy` needs Lite to fit,
//! `slow` never finishes, `crash` ends the helper, `clip` has a video, and `asks` has a button
//! for everything a page can ask.

use crate::address::host;
use crate::helper::SLOTS;
use crate::proto::{
    AskKind, Cmd, Dir, Event, Fail, Field, FieldKind, Got, Look, Media, Place, Sites, Spot, VERSION,
};
use gh0st_app::frames::Ring;
use gh0st_app::sidecar::Link;
use gh0st_core::rt;
use gh0st_ui::color::hex;
use gh0st_ui::font::Font;
use gh0st_ui::text::wrap;
use gh0st_ui::{Canvas, Rect, Theme};
use std::collections::HashMap;

/// How far past the screen a jump looks, and scrolls to.
const REACH: i32 = 80;
/// A page is this many screens wide and tall, but for a phone site's.
const WIDE: i32 = 3;

#[derive(Clone, Debug)]
enum Block {
    Head(String),
    Text(String),
    Link(String, String),
    /// Kind, label, hint, value.
    Field(FieldKind, String, String, String),
    Button(String, String),
}

struct Fake {
    link: Link,
    ring: Ring,
    seq: u32,
    slot: u32,
    w: i32,
    h: i32,
    room: i32,
    /// Addresses visited, and which shows.
    trail: Vec<String>,
    at: usize,
    page: Vec<Block>,
    y: i32,
    size: u16,
    desktop: bool,
    /// Where a page is looked at one to one.
    look: Option<(i32, i32)>,
    wrap: bool,
    /// The open field's id, its block, and a text still coming.
    field: Option<(u32, usize)>,
    ids: u32,
    parts: String,
    /// Tabs not in front: where each was.
    kept: HashMap<u32, (Vec<String>, usize, i32)>,
    sites: [Vec<String>; Sites::ALL.len()],
    phones: bool,
    /// A video plays, and it fills the screen.
    plays: bool,
    full: bool,
    /// The article alone shows, in these colours.
    reader: Option<Look>,
    found: usize,
    theme: Theme,
}

/// What the `asks` page's buttons do, by the word in their address.
const ASKS: [(&str, &str); 8] = [
    ("Say hello", "alert"),
    ("Delete it", "confirm"),
    ("Your name", "prompt"),
    ("Members", "login"),
    ("Leave", "leave"),
    ("Country", "choice"),
    ("Send a photo", "upload"),
    ("Get the file", "save"),
];
const COUNTRIES: [&str; 9] = [
    "Austria", "Belgium", "Croatia", "Denmark", "Estonia", "Finland", "Greece", "Hungary",
    "Iceland",
];

fn s(t: &str) -> String {
    t.to_string()
}

fn field_of(k: FieldKind, label: &str, hint: &str) -> Block {
    Block::Field(k, s(label), s(hint), String::new())
}

fn page_of(url: &str) -> (String, Vec<Block>) {
    let h = host(url);
    let link = |t: &str, u: &str| Block::Link(s(t), s(u));
    if h.starts_with("form") {
        let field = |k, l: &str, h: &str, v: &str| Block::Field(k, s(l), s(h), s(v));
        return (
            s("Sign in"),
            vec![
                Block::Head(s("Sign in")),
                field(FieldKind::Email, "Email", "you@example.com", ""),
                field(FieldKind::Password, "Password", "", ""),
                Block::Button(s("Sign in"), s("https://news.test/")),
                link("Forgot your password?", "https://news.test/lost"),
                Block::Head(s("Leave a comment")),
                field(
                    FieldKind::Long,
                    "Your comment",
                    "Be kind",
                    "First line\nSecond",
                ),
                Block::Button(s("Send"), s("https://news.test/thanks")),
            ],
        );
    }
    if h.starts_with("asks") {
        let mut v = vec![
            Block::Head(s("Ask me")),
            field_of(FieldKind::Date, "Born", ""),
        ];
        v.extend(ASKS.map(|(t, w)| Block::Button(s(t), format!("do:{w}"))));
        return (s("Ask me"), v);
    }
    if let Some(q) = url.split_once("?q=").map(|(_, q)| q.replace('+', " ")) {
        let mut v = vec![Block::Field(
            FieldKind::Search,
            s("Search"),
            s("Search the web"),
            q.clone(),
        )];
        for i in 1..=6 {
            v.push(Block::Link(
                format!("{q}: result {i}"),
                format!("https://site{i}.test/"),
            ));
            v.push(Block::Text(format!(
                "What site {i} says about {q}, in a line or two of plain words."
            )));
        }
        return (format!("{q} at Search"), v);
    }
    let words = [
        "A pocket computer needs a browser that reads well at arm's length, \
         with text you can size and links you can reach from the keys.",
        "The page is laid out for a narrow screen, so nothing runs off the \
         side. Tab goes to the next link.",
        "Pictures load small, trackers don't load at all, and the page rests \
         when you do.",
    ];
    let mut v = vec![
        Block::Head(s("Small screens, big web")),
        Block::Text(s(words[0])),
        link("How it was built", "https://news.test/built"),
        link("What it leaves out", "https://news.test/out"),
        Block::Text(s(words[1])),
        link("Sign in", "https://form.test/"),
    ];
    for i in 1..=5 {
        v.push(Block::Head(format!("Part {i}")));
        v.push(Block::Text(s(words[i % 3])));
        v.push(Block::Link(
            format!("More on part {i}"),
            format!("https://news.test/{i}"),
        ));
    }
    (s("Small screens, big web"), v)
}

/// Runs until `quit` or the app hangs up.
pub fn serve(link: Link, ring: Ring) {
    let mut f = Fake {
        link,
        ring,
        seq: 0,
        slot: 0,
        w: 320,
        h: 170,
        room: 90,
        trail: Vec::new(),
        at: 0,
        page: Vec::new(),
        y: 0,
        size: 100,
        desktop: true,
        look: None,
        wrap: true,
        field: None,
        ids: 0,
        parts: String::new(),
        kept: HashMap::new(),
        sites: Default::default(),
        phones: false,
        plays: false,
        full: false,
        reader: None,
        found: 0,
        theme: Theme::default(),
    };
    loop {
        let mut fds = [rt::pollfd(f.link.fd())];
        let _ = rt::wait(&mut fds, Some(rt::now_ms() + 1000));
        while let Some(m) = f.link.recv() {
            let Some((cmd, more)) = Cmd::parse(&m) else {
                continue;
            };
            if !f.run(cmd, more) {
                return;
            }
        }
        if f.link.closed() {
            return;
        }
    }
}

impl Fake {
    fn say(&self, e: Event) {
        let f = e.fields();
        let refs: Vec<&str> = f.iter().map(String::as_str).collect();
        self.link.send(&refs);
    }

    fn url(&self) -> &str {
        self.trail.get(self.at).map_or("", String::as_str)
    }

    /// The size the page is laid out in.
    fn view(&self) -> (i32, i32) {
        if self.desktop {
            (self.w * WIDE, self.h * WIDE)
        } else {
            (self.w, self.h)
        }
    }

    fn font(&self) -> (Font, i32) {
        let f = &self.theme.f;
        match self.size {
            0..=85 => (f.small, 17),
            86..=129 => (f.body, 20),
            _ => (f.title, 24),
        }
    }

    /// Each block's place on the page, and the page's height.
    fn lay(&self) -> (Vec<Rect>, i32) {
        let (f, line) = self.font();
        let w = if self.wrap { self.w } else { self.view().0 } - 16;
        let mut y = 8;
        let mut out = Vec::new();
        for b in &self.page {
            let (bw, bh) = match b {
                Block::Head(t) => {
                    let l = wrap(self.theme.f.title, t, w).len() as i32;
                    (w, l * 26)
                }
                Block::Text(t) => (w, wrap(f, t, w).len() as i32 * line),
                Block::Link(t, _) => (f.measure(t).min(w), line),
                Block::Field(k, ..) => {
                    let h = if *k == FieldKind::Long { 60 } else { 26 };
                    (w.min(300), 18 + h)
                }
                Block::Button(t, _) => (f.measure(t) + 24, 26),
            };
            out.push(Rect::new(8, y, bw, bh));
            y += bh + 8;
        }
        (out, y + 24)
    }

    fn max(&self) -> i32 {
        (self.lay().1 - self.view().1).max(0)
    }

    fn open(&mut self) -> bool {
        let url = self.url().to_string();
        let h = host(&url).to_string();
        self.field = None;
        if h.starts_with("crash") {
            return false;
        }
        let listed = |l: Sites| self.sites[l as usize].contains(&h);
        let phone = listed(Sites::Phone) || self.phones && !listed(Sites::Wide);
        let wide = !phone && self.reader.is_none();
        let lite = listed(Sites::Lite);
        self.desktop = wide;
        self.look = None;
        self.say(Event::Desktop(wide));
        self.say(Event::Url(url.clone()));
        self.say(Event::Secure(url.starts_with("https:")));
        self.say(Event::Nav {
            back: self.at > 0,
            forward: self.at + 1 < self.trail.len(),
        });
        let fail = match h.split('.').next().unwrap_or("") {
            "offline" => Some(Fail::Offline),
            "nowhere" => Some(Fail::NotFound),
            "unsafe" => Some(Fail::Unsafe),
            _ => None,
        };
        if let Some(f) = fail {
            self.say(Event::Fail(f, s(f.word())));
            return true;
        }
        if h.starts_with("heavy") && !lite {
            self.say(Event::Crashed { memory: true });
            return true;
        }
        self.say(Event::Load(Some(40)));
        let (title, page) = page_of(&url);
        self.page = page;
        if self.reader.is_some() {
            self.page
                .retain(|b| matches!(b, Block::Head(_) | Block::Text(_) | Block::Link(..)));
        }
        self.say(Event::Reader(Some(self.reader.is_some())));
        self.y = 0;
        self.say(Event::Title(title));
        self.say_at();
        self.frame();
        (self.plays, self.full) = (false, false);
        if h.starts_with("clip") {
            self.say(Event::Media {
                has: true,
                plays: false,
            });
        }
        if !h.starts_with("slow") {
            self.say(Event::Load(None));
        }
        true
    }

    fn visit(&mut self, url: String) -> bool {
        if !self.trail.is_empty() {
            self.trail.truncate(self.at + 1);
        }
        self.trail.push(url);
        self.at = self.trail.len() - 1;
        self.reader = None;
        self.open()
    }

    /// The page as it is now, into the next slot.
    fn frame(&mut self) {
        let (vw, vh) = self.view();
        let mut c = Canvas::new(vw, vh);
        self.paint(&mut c);
        self.seq += 2;
        self.slot = (self.slot + 1) % SLOTS;
        let (w, h) = (self.w, self.h);
        let from = self.look;
        let k = if self.desktop && from.is_none() {
            WIDE
        } else {
            1
        };
        let (ox, oy) = from.unwrap_or((0, 0));
        self.ring
            .write(self.slot, self.seq, w as u16, h as u16, |px| {
                for y in 0..h {
                    for x in 0..w {
                        px[(y * w + x) as usize] = shrink(&c, ox + x * k, oy + y * k, k);
                    }
                }
            });
        self.say(Event::Frame {
            slot: self.slot,
            seq: self.seq,
        });
    }

    fn paint(&self, c: &mut Canvas) {
        let (mut ink, mut blue, soft) = (hex("#202124"), hex("#1a56c4"), hex("#80868b"));
        let (mut paper, well) = (hex("#ffffff"), hex("#eef1f4"));
        if let Some(l) = &self.reader {
            [paper, ink, _, blue] = [0, 1, 2, 3].map(|i| hex(&l.colours[i]));
        }
        if self.full {
            let b = c.bounds();
            c.fill(b, hex("#101820"));
            c.fill(Rect::new(0, b.h * 2 / 3, b.w, b.h / 3), hex("#24404a"));
            return;
        }
        c.fill(c.bounds(), paper);
        let (f, line) = self.font();
        let head = self.theme.f.title;
        for (b, r) in self.page.iter().zip(self.lay().0) {
            let y = r.y - self.y;
            if y > c.height() || y + r.h < 0 {
                continue;
            }
            let base = |y: i32, h: i32, f: Font| y + (h + f.cap()) / 2;
            match b {
                Block::Head(t) => {
                    for (i, l) in wrap(head, t, r.w).iter().enumerate() {
                        head.draw(c, r.x, base(y + i as i32 * 26, 26, head), l, ink);
                    }
                }
                Block::Text(t) => {
                    for (i, l) in wrap(f, t, r.w).iter().enumerate() {
                        f.draw(c, r.x, base(y + i as i32 * line, line, f), l, ink);
                    }
                }
                Block::Link(t, _) => {
                    f.draw_elided(c, r.x, base(y, line, f), t, r.w, blue);
                    c.fill(Rect::new(r.x, y + line - 2, r.w, 1), blue);
                }
                Block::Button(t, _) => {
                    c.round_rect(Rect::new(r.x, y, r.w, r.h), 4, blue);
                    f.draw(c, r.x + 12, base(y, r.h, f), t, paper);
                }
                Block::Field(k, label, hint, value) => {
                    let small = self.theme.f.small;
                    small.draw(c, r.x, base(y, 17, small), label, ink);
                    let b = Rect::new(r.x, y + 18, r.w, r.h - 18);
                    c.fill(b, well);
                    c.stroke_round_rect(b, 2, soft);
                    let dots = "\u{2022}".repeat(value.chars().count());
                    let (t, col) = match (value.is_empty(), k) {
                        (true, _) => (hint.as_str(), soft),
                        (_, FieldKind::Password) => (dots.as_str(), ink),
                        _ => (value.as_str(), ink),
                    };
                    for (i, l) in t.lines().take(2).enumerate() {
                        let y = b.y + i as i32 * line;
                        f.draw_elided(c, b.x + 6, base(y, 26, f), l, b.w - 12, col);
                    }
                }
            }
        }
    }

    /// A place on the screen as one on the page.
    fn spot(&self, x: i32, y: i32) -> (i32, i32) {
        match (self.desktop, self.look) {
            (true, None) => (x * WIDE, y * WIDE + self.y),
            (true, Some((ox, oy))) => (x + ox, y + oy + self.y),
            _ => (x, y + self.y),
        }
    }

    /// A block on the page as the screen shows it.
    fn place(&self, r: Rect) -> Place {
        let y = r.y - self.y;
        let (x, y, w, h) = match (self.desktop, self.look) {
            (true, None) => (r.x / WIDE, y / WIDE, r.w / WIDE, r.h / WIDE),
            (true, Some((ox, oy))) => (r.x - ox, y - oy, r.w, r.h),
            _ => (r.x, y, r.w, r.h),
        };
        Place { x, y, w, h }
    }

    fn scroll_to(&mut self, y: i32) {
        let to = y.clamp(0, self.max());
        if to != self.y {
            self.y = to;
            self.say_at();
            self.frame();
        }
    }

    fn say_at(&self) {
        let (vw, vh) = self.view();
        let k = if self.desktop { WIDE } else { 1 };
        self.say(match self.look {
            Some((x, y)) => Event::At {
                y: self.y + y,
                max: self.max() + vh - self.h,
                x,
                max_x: vw - self.w,
                close: true,
            },
            None => Event::At {
                y: self.y / k,
                max: self.max() / k,
                x: 0,
                max_x: 0,
                close: false,
            },
        });
    }

    /// Around the part of the page one to one first, then down the page.
    fn scroll(&mut self, dx: i32, dy: i32) {
        let (vw, vh) = self.view();
        let Some((x, y)) = self.look else {
            let k = if self.desktop { WIDE } else { 1 };
            return self.scroll_to(self.y + dy * k);
        };
        let nx = (x + dx).clamp(0, vw - self.w);
        let ny = (y + dy).clamp(0, vh - self.h);
        self.look = Some((nx, ny));
        self.y = (self.y + dy - (ny - y)).clamp(0, self.max());
        self.say_at();
        self.frame();
    }

    fn jump(&mut self, d: Dir, x: i32, y: i32) {
        let (px, py) = self.spot(x, y);
        let (top, end) = (self.y, self.y + self.view().1);
        let (dx, dy) = d.unit();
        let mut best: Option<(i32, usize, Rect)> = None;
        for (i, (b, r)) in self.page.iter().zip(self.lay().0).enumerate() {
            if matches!(b, Block::Head(_) | Block::Text(_)) {
                continue;
            }
            let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2);
            let seen = cy >= top + dy.min(0) * REACH && cy < end + dy.max(0) * REACH;
            let inside = r.contains(px, py);
            let ahead = if dy != 0 {
                (cy - py) * dy
            } else {
                (cx - px) * dx
            };
            if !seen || inside || ahead <= 2 {
                continue;
            }
            let off = if dy != 0 {
                (r.x - px).max(px - r.right()).max(0)
            } else {
                (r.y - py).max(py - r.bottom()).max(0) * 4
            };
            let cost = ahead + off;
            if best.is_none_or(|(c, ..)| cost < c) {
                best = Some((cost, i, r));
            }
        }
        let Some((_, i, r)) = best else {
            return self.say(Event::Spot(None));
        };
        if r.y < self.y + 24 {
            self.scroll_to(r.y - 40);
        } else if r.bottom() > end - 24 {
            self.scroll_to(r.bottom() + 40 - self.view().1);
        }
        if let Some((x, y)) = self.look {
            // Close up, the screen goes to it.
            let at = r.y - self.y;
            if at < y || at + r.h > y + self.h {
                let to = (at + r.h / 2 - self.h / 2).clamp(0, self.view().1 - self.h);
                self.look = Some((x, to));
                self.say_at();
                self.frame();
            }
        }
        let kind = match self.page[i] {
            Block::Field(..) => Spot::Field,
            Block::Button(..) => Spot::Button,
            _ => Spot::Link,
        };
        self.say(Event::Spot(Some((kind, self.place(r)))));
    }

    fn open_field(&mut self, i: usize) {
        let r = self.lay().0[i];
        // Above the field the app draws.
        if self.desktop {
            let (vw, vh) = self.view();
            let y = r.y + r.h / 2 - self.y - self.room / 2;
            self.look = Some(((r.x - 8).clamp(0, vw - self.w), y.clamp(0, vh - self.h)));
            self.say_at();
        } else {
            self.scroll_to(r.bottom() + 8 - self.room);
        }
        let more = self.page[i + 1..]
            .iter()
            .any(|b| matches!(b, Block::Field(..)));
        let Block::Field(kind, label, hint, value) = &self.page[i] else {
            return;
        };
        // A name right before a password makes a sign-in form.
        let password = |i: usize| {
            matches!(
                self.page.get(i),
                Some(Block::Field(FieldKind::Password, ..))
            )
        };
        let login = match i.checked_sub(1).map(|p| &self.page[p]) {
            Some(Block::Field(_, _, _, name)) if password(i) => Some(name.clone()),
            _ => (password(i) || password(i + 1)).then(String::new),
        };
        self.ids += 1;
        let id = self.ids;
        self.say(Event::Field(Field {
            id,
            kind: *kind,
            label: label.clone(),
            hint: hint.clone(),
            max: 0,
            more,
            at: self.place(r),
            login,
        }));
        for e in Event::values(id, 0, value) {
            self.say(e);
        }
        self.field = Some((id, i));
    }

    fn click(&mut self, x: i32, y: i32) -> bool {
        let (px, py) = self.spot(x, y);
        let hit = self.lay().0.iter().position(|r| r.contains(px, py));
        match hit.map(|i| (i, self.page[i].clone())) {
            Some((_, Block::Button(_, u))) if u.starts_with("do:") => {
                self.ask(&u[3..]);
                true
            }
            Some((_, Block::Link(_, u) | Block::Button(_, u))) => self.visit(u),
            Some((i, Block::Field(..))) => {
                self.open_field(i);
                true
            }
            _ => true,
        }
    }

    fn ask(&mut self, what: &str) {
        self.ids += 1;
        let id = self.ids;
        let (kind, text, value) = match what {
            "alert" => (AskKind::Alert, "Hello from the page.", ""),
            "confirm" => (AskKind::Confirm, "Delete this for good?", ""),
            "prompt" => (AskKind::Prompt, "What is your name?", "Ghost"),
            "login" => (AskKind::Login, "Members only", ""),
            "leave" => (AskKind::Leave, "", ""),
            "save" => (AskKind::Save, "../Yearly report.pdf", "2411724"),
            "clip" => (AskKind::Save, "a.mp4", "2411724"),
            "choice" => {
                let n = COUNTRIES.len() as u32;
                self.say(Event::Choice { id, n });
                for (n, t) in COUNTRIES.iter().enumerate() {
                    self.say(Event::Item {
                        id,
                        n: n as u32,
                        now: n == 2,
                        text: s(t),
                    });
                }
                return;
            }
            _ => {
                return self.say(Event::Upload {
                    id,
                    many: false,
                    types: vec![s("image/*")],
                });
            }
        };
        self.say(Event::Ask {
            id,
            kind,
            host: host(self.url()).to_string(),
            text: s(text),
            value: s(value),
        });
    }

    /// The page says what it heard: its title is the last answer.
    fn heard(&self, what: String) {
        self.say(Event::Title(what));
        self.say(Event::Load(Some(99)));
        self.say(Event::Load(None));
    }

    fn step_field(&mut self, id: u32, on: bool) {
        let Some((_, i)) = self.field.filter(|f| f.0 == id) else {
            return;
        };
        let is = |b: &Block| matches!(b, Block::Field(..));
        let to = if on {
            (i + 1..self.page.len()).find(|&k| is(&self.page[k]))
        } else {
            (0..i).rev().find(|&k| is(&self.page[k]))
        };
        match to {
            Some(k) => self.open_field(k),
            None => {
                self.field = None;
                self.say(Event::Gone(id));
            }
        }
    }

    /// False to end.
    fn run(&mut self, cmd: Cmd, more: bool) -> bool {
        match cmd {
            Cmd::Hello { w, h, room } => {
                (self.w, self.h, self.room) = (w as i32, h as i32, room as i32);
                self.say(Event::Hello {
                    version: s(VERSION),
                    engine: s("fake"),
                });
            }
            Cmd::Open(u) => return self.visit(u),
            Cmd::Back if self.at > 0 => {
                self.reader = None;
                self.at -= 1;
                return self.open();
            }
            Cmd::Forward if self.at + 1 < self.trail.len() => {
                self.at += 1;
                return self.open();
            }
            Cmd::Reload => {
                self.reader = None;
                return self.open();
            }
            Cmd::Reader(l) => {
                if l.is_some() && self.page.iter().any(|b| matches!(b, Block::Field(..))) {
                    self.say(Event::Reader(None));
                } else {
                    self.reader = l;
                    return self.open();
                }
            }
            Cmd::Stop => self.say(Event::Load(None)),
            Cmd::Click(x, y) => return self.click(x, y),
            Cmd::Scroll(dx, dy) | Cmd::Glide(dx, dy) => self.scroll(dx, dy),
            Cmd::End(end) => self.scroll_to(if end { i32::MAX / 2 } else { 0 }),
            Cmd::Jump(d, x, y) => self.jump(d, x, y),
            Cmd::TextSize(p) => {
                self.size = p;
                self.y = self.y.min(self.max());
                self.frame();
            }
            Cmd::Phones(on) => self.phones = on,
            Cmd::Look { close, x, y, from } if self.desktop => {
                let (vw, vh) = self.view();
                let at = self
                    .look
                    .map_or((x * WIDE, y * WIDE), |l| (x + l.0, y + l.1));
                self.look = close.then(|| {
                    (
                        // Lined up with its text, which is all at the left.
                        match from.0 * WIDE {
                            x if x < self.w / 2 => 0,
                            x => x.min(vw - self.w),
                        },
                        (from.1 * WIDE).clamp(0, vh - self.h),
                    )
                });
                self.say_at();
                self.say(match self.look {
                    Some(l) => Event::Point(at.0 - l.0, at.1 - l.1),
                    None => Event::Point(at.0 / WIDE, at.1 / WIDE),
                });
                self.frame();
            }
            Cmd::Wrap(on) => {
                self.wrap = on;
                self.frame();
            }
            Cmd::Set { id, text, .. } => {
                self.parts.push_str(&text);
                if !more {
                    let text = std::mem::take(&mut self.parts);
                    if let Some((_, i)) = self.field.filter(|f| f.0 == id)
                        && let Block::Field(.., v) = &mut self.page[i]
                    {
                        *v = text;
                        self.frame();
                    }
                }
            }
            Cmd::Go(id) => {
                if let Some((_, i)) = self.field.take_if(|f| f.0 == id)
                    && let Block::Field(k, _, _, v) = &self.page[i]
                {
                    let to = if *k == FieldKind::Search {
                        format!("https://search.test/?q={}", v.replace(' ', "+"))
                    } else {
                        s("https://news.test/")
                    };
                    return self.visit(to);
                }
            }
            Cmd::Next(id) => self.step_field(id, true),
            Cmd::Prev(id) => self.step_field(id, false),
            Cmd::Done(_) => self.field = None,
            Cmd::Answer {
                id,
                yes,
                text,
                secret,
            } => {
                if text.ends_with(".pdf") {
                    let _ = std::fs::write(&text, "a report");
                    let got = Got::Part(40);
                    self.say(Event::Download { id, got });
                } else if text.ends_with(".mp4") {
                    let _ = std::fs::write(&text, "a clip");
                    self.say(Event::Download { id, got: Got::Done });
                } else if text == "wrong" {
                    self.say(Event::Ask {
                        id,
                        kind: AskKind::LoginAgain,
                        host: host(self.url()).to_string(),
                        text: String::new(),
                        value: String::new(),
                    });
                }
                self.heard(format!("{yes} {text} {secret}"));
            }
            Cmd::Pick { item, .. } => self.heard(format!("picked {item:?}")),
            Cmd::Files { paths, .. } => {
                let there = paths.iter().filter(|p| std::fs::read(p).is_ok()).count();
                self.heard(format!("{there} files"));
            }
            Cmd::Cancel(id) => self.say(Event::Download {
                id,
                got: Got::Failed,
            }),
            Cmd::Key(k) => self.heard(format!("key {k}")),
            Cmd::Find(t) => {
                let has = |b: &Block| match b {
                    Block::Head(w) | Block::Text(w) | Block::Link(w, _) => {
                        w.to_lowercase().contains(&t.to_lowercase())
                    }
                    _ => false,
                };
                self.found = 0;
                if !t.is_empty() {
                    let n = self.page.iter().filter(|b| has(b)).count();
                    self.say(Event::Found(n as u32));
                }
            }
            Cmd::FindNext(on) => {
                self.found = if on {
                    self.found + 1
                } else {
                    self.found.saturating_sub(1)
                };
                self.scroll_to(self.found as i32 * 60);
            }
            Cmd::Link(x, y) => {
                let (px, py) = self.spot(x, y);
                let hit = self.lay().0.iter().position(|r| r.contains(px, py));
                self.say(Event::Link(match hit.map(|i| &self.page[i]) {
                    Some(Block::Link(_, u)) => u.clone(),
                    _ => String::new(),
                }));
            }
            Cmd::Tab { from, to, url, .. } => {
                let was = (std::mem::take(&mut self.trail), self.at, self.y);
                self.kept.insert(from, was);
                self.at = 0;
                if let Some((trail, at, y)) = self.kept.remove(&to).filter(|_| !url.is_empty()) {
                    (self.trail, self.at) = (trail, at);
                    let on = self.open();
                    self.scroll_to(y);
                    return on;
                }
                if !url.is_empty() {
                    return self.visit(url);
                }
            }
            Cmd::Shut(id) => {
                self.kept.remove(&id);
            }
            Cmd::Media(Media::Play) => {
                self.plays = !self.plays;
                self.say(Event::Media {
                    has: true,
                    plays: self.plays,
                });
            }
            Cmd::Media(Media::Seek(n)) => self.heard(format!("seek {n}")),
            Cmd::Media(Media::Full) => {
                self.full = !self.full;
                self.say(Event::Full(self.full));
                self.frame();
            }
            Cmd::Media(Media::File) => {
                self.say(Event::Clip(format!("{}/a.mp4", self.url())));
            }
            Cmd::Save(_) => self.ask("clip"),
            Cmd::Sites(l, h) => self.sites[l as usize] = h,
            Cmd::Sleep(_) => return false,
            Cmd::Quit => return false,
            _ => {}
        }
        true
    }
}

/// The mean of a `k` by `k` block, as RGB565.
fn shrink(c: &Canvas, x: i32, y: i32, k: i32) -> u16 {
    if k == 1 {
        return c.get(x, y);
    }
    let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
    for py in y..y + k {
        for px in x..x + k {
            let p = c.get(px, py) as u32;
            r += p >> 11;
            g += p >> 5 & 63;
            b += p & 31;
        }
    }
    let n = (k * k) as u32;
    (((r / n) << 11) | ((g / n) << 5) | (b / n)) as u16
}

/// `gh0st-browser --fake-helper`: the fake as a process, for `--sim` runs.
pub fn main() -> std::process::ExitCode {
    #[cfg(target_os = "linux")]
    // SAFETY: prctl with a signal number.
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
    }
    match crate::helper::inherited() {
        Ok((link, ring)) => {
            serve(link, ring);
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("gh0st-browser --fake-helper: {e}");
            std::process::ExitCode::from(2)
        }
    }
}
