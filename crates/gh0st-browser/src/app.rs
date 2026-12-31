//! The browser's one page: the address field with what it finds, the web
//! page under its cursor, and a field of that page while it takes text.

use crate::address::{self, Engine};
use crate::cursor::{self, Cursor};
use crate::helper::{Helper, Profile, Source};
use crate::proto::{
    Cmd, Dir, Event, Fail, Field, FieldKind, Look, Media, Place, Sites, Spot, VERSION,
};
use crate::store::{Hit, Store, list_site};
use crate::tabs::Tabs;
use gh0st_app::Pick;
use gh0st_app::frames::SCREEN_PX;
use gh0st_app::gfx::{Canvas, Rect, Theme};
use gh0st_app::media::Picture;
use gh0st_app::prelude::*;
use gh0st_app::secret::Keyring;
use gh0st_ui::theme::DRAG_SLOP;
use gh0st_ui::widgets;
use std::collections::VecDeque;
use std::path::PathBuf;

mod asks;
mod logins;
mod tab_list;

use asks::{Ask, Asks};
use logins::Logins;

const GO: u32 = 1;
const OUT: u32 = 2;
const IN: u32 = 3;
const CLICK: u32 = 4;
const PAGE_DOWN: u32 = 5;
const PAGE_UP: u32 = 6;
const TOP: u32 = 7;
const END: u32 = 8;
const RELOAD: u32 = 9;
const FORWARD: u32 = 10;
const BOOKMARK: u32 = 11;
const PHONE: u32 = 12;
const ENGINE: u32 = 13;
const FORGET: u32 = 14;
const LONG_DONE: u32 = 15;
const TABS: u32 = 16;
const NEW_TAB: u32 = 17;
const PRIVATE_TAB: u32 = 18;
const CLOSE_TAB: u32 = 19;
const FIND: u32 = 20;
const PREVIOUS: u32 = 21;
const OPEN_NEW: u32 = 22;
const COPY_LINK: u32 = 23;
const COPY: u32 = 24;
const KEYS: u32 = 25;
const SAVED: u32 = 26;
const STOP_SAVING: u32 = 27;
/// An option from a page's own list.
const PICKED: u32 = 28;
const READER: u32 = 29;
const LITE: u32 = 30;
const BLOCK: u32 = 31;
const PLAY: u32 = 32;
const FULL: u32 = 33;
const IN_MEDIA: u32 = 34;
const WRAP: u32 = 35;
const OPEN_AS: u32 = 36;
const NEXT_LINK: u32 = 37;

/// The dialog that asks what to find.
const FIND_TEXT: u32 = 1;
/// Left and Right on a video that fills the screen, in seconds.
const SEEK: i32 = 10;
/// The folder downloads go to, in the user's home.
const DOWNLOADS: &str = "Downloads";

const ENGINE_KEY: &str = "gh0st.browser.search";
const SIZE_KEY: &str = "gh0st.browser.text";
const WRAP_KEY: &str = "gh0st.browser.wrap";
const PHONES_KEY: &str = "gh0st.browser.phones";
/// What `OPEN_AS` offers.
const LAYOUTS: [&str; 2] = ["Desktop", "Mobile"];
/// With less memory than this left, in MB, the page in front goes too.
const SPARE_MB: u64 = 32;

/// The whole width of a page is this many screens: what the frame over it
/// shows is one.
const WIDE: i32 = 3;
/// How thick the frame is drawn.
const FRAME_W: i32 = 2;
/// Text sizes in percent, for 5 and 7 where a page is as wide as the
/// screen: a phone site and Reader.
const SIZES: [u16; 8] = [70, 85, 100, 115, 130, 150, 175, 200];
const SIZE_100: usize = 2;

/// Rows under the address field at most.
const FOUND: usize = 40;
/// Jumps asked for ahead of their answers.
const JUMPS: usize = 3;
/// How far an arrow's step past an edge scrolls, down or across.
const NUDGE: i32 = 56;
/// Scrolled down this far, the bars leave.
const AWAY: i32 = 24;
/// The scroll mark stays this long after the page rests.
const MARK_MS: u64 = 900;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    /// The address field.
    Go,
    /// The web page.
    Web,
    Tabs,
}

/// What is known of the page in front.
#[derive(Default)]
struct Doc {
    url: String,
    title: String,
    secure: bool,
    load: Option<u8>,
    back: bool,
    forward: bool,
    fail: Option<Fail>,
    /// Its process died: true for want of memory.
    crashed: Option<bool>,
    y: i32,
    max: i32,
    /// How far right the screen is on it, close up.
    x: i32,
    max_x: i32,
    /// These places are close up.
    close: bool,
    /// A picture of it has come.
    drawn: bool,
    /// That picture is of its whole width.
    whole: bool,
    /// The helper doesn't have it: it loads when it is looked at.
    asleep: bool,
    /// Its article alone shows.
    reader: bool,
    /// It has sound or video.
    media: bool,
    /// A video on it fills the screen.
    full: bool,
}

/// A field of the page, open for typing.
struct Typing {
    field: Field,
    /// Its text has come from the page.
    ready: bool,
    line: TextField,
    long: TextArea,
    /// A text still coming in parts.
    parts: String,
    /// How many times the text went to the page.
    rev: u32,
}

impl Typing {
    fn new(field: Field) -> Typing {
        let line = if field.kind == FieldKind::Password {
            TextField::masked()
        } else {
            TextField::new()
        };
        Typing {
            field,
            ready: false,
            line,
            long: TextArea::new(),
            parts: String::new(),
            rev: 0,
        }
    }

    fn is_long(&self) -> bool {
        self.field.kind == FieldKind::Long
    }

    fn text(&self) -> &str {
        if self.is_long() {
            self.long.text()
        } else {
            self.line.text()
        }
    }

    /// The text for the page, counted.
    fn sent(&mut self) -> Cmd {
        self.rev += 1;
        Cmd::Set {
            id: self.field.id,
            rev: self.rev,
            text: self.text().to_string(),
        }
    }

    fn set(&mut self, s: &str) {
        if self.is_long() {
            self.long.set(s);
        } else {
            self.line.set(&s.replace(['\n', '\r'], " "));
        }
    }

    fn name(&self) -> &str {
        match (&self.field.label, &self.field.hint) {
            (l, _) if !l.is_empty() => l,
            (_, h) if !h.is_empty() => h,
            _ => match self.field.kind {
                FieldKind::Password => "Password",
                FieldKind::Email => "Email",
                FieldKind::Phone => "Phone",
                FieldKind::Url => "Address",
                FieldKind::Number => "Number",
                FieldKind::Search => "Search",
                _ => "Text",
            },
        }
    }
}

pub struct Browser {
    source: Source,
    dir: Option<PathBuf>,
    first: Option<String>,
    helper: Option<Helper>,
    watch: Option<Watch>,
    /// The helper is not there, or won't start.
    missing: bool,
    view: View,
    doc: Doc,
    px: Picture,
    cursor: Cursor,
    /// Where it was when the page was last asked for another zoom.
    aim: (i32, i32),
    /// A mouse aims the cursor: a new page leaves it where it is.
    mouse: bool,
    /// A finger touched last, and needs no cursor.
    finger: bool,
    /// A button or a finger is down: where the page was last pulled from,
    /// and whether it was pulled at all.
    pull: Option<((i32, i32), bool)>,
    /// The side the mouse pushes against, which the page moves to.
    push: Option<Dir>,
    /// The link or field a jump landed on, drawn with a ring.
    spot: Option<(Spot, Place)>,
    /// Jumps the page hasn't answered.
    jumps: VecDeque<Dir>,
    /// Answers to jumps no one waits for any more.
    stale: usize,
    /// The bars are on the page.
    bars: bool,
    /// Scrolled this far down since the bars last came or went.
    away: i32,
    glide: Option<Timer>,
    /// When the glide's timer last fired.
    ticked: u64,
    mark: Option<Timer>,
    typing: Option<Typing>,
    size: usize,
    tabs: Tabs,
    /// The tab the helper still has, when another is current.
    from: Option<u32>,
    asks: Asks,
    logins: Logins,
    /// What Find looks for, while its matches are marked.
    finding: Option<String>,
    find_text: String,
    /// The next link the helper names is to be copied, not opened.
    copying: bool,
    /// Every key goes to the page.
    keys: bool,
    /// The lists of sites private tabs add to. Never written down.
    private_sites: [Vec<String>; Sites::ALL.len()],
    /// Sites are as on a phone, but for the ones listed.
    phones: bool,
    /// The page is laid out as on a computer, wider than the screen.
    desktop: bool,
    /// Its whole width shows, with a frame over what Enter brings close.
    overview: bool,
    /// Text is no wider than the screen.
    wrap: bool,
    engine: Engine,
    store: Store,
    entry: TextField,
    found: Vec<Hit>,
    list: List,
    screen: (i32, i32),
    /// Memory left, in MB.
    spare: fn() -> Option<u64>,
}

impl Default for Browser {
    fn default() -> Browser {
        Browser::new()
    }
}

impl Browser {
    pub fn new() -> Browser {
        Browser::with(Source::from_env(), None, None)
    }

    /// With this keyring in place of the session bus's.
    pub fn keyring(self, ring: Keyring) -> Browser {
        Browser {
            logins: Logins::over(ring),
            ..self
        }
    }

    /// Over `source`, remembering in `dir`, or in the app's data folder
    /// with none, and opening `url` first.
    pub fn with(source: Source, dir: Option<PathBuf>, url: Option<&str>) -> Browser {
        Browser {
            source,
            dir,
            first: url.map(str::to_string),
            helper: None,
            watch: None,
            missing: false,
            view: View::Go,
            doc: Doc::default(),
            px: Picture::default(),
            cursor: Cursor::new(320, 170),
            aim: (0, 0),
            mouse: false,
            finger: false,
            pull: None,
            push: None,
            spot: None,
            jumps: VecDeque::new(),
            stale: 0,
            bars: true,
            away: 0,
            glide: None,
            ticked: 0,
            mark: None,
            typing: None,
            size: SIZE_100,
            tabs: Tabs::default(),
            from: None,
            asks: Asks::default(),
            logins: Logins::default(),
            finding: None,
            find_text: String::new(),
            copying: false,
            keys: false,
            private_sites: Default::default(),
            phones: false,
            desktop: true,
            overview: true,
            wrap: true,
            engine: address::ENGINES[0],
            store: Store::none(),
            entry: TextField::new(),
            found: Vec::new(),
            list: List::new(),
            screen: (320, 170),
            spare: || gh0st_app::system::memory().map(|(used, all)| all - used),
        }
    }

    /// With this much memory left, in MB.
    pub fn spare(self, spare: fn() -> Option<u64>) -> Browser {
        Browser { spare, ..self }
    }

    fn send(&self, c: Cmd) -> bool {
        self.helper.as_ref().is_some_and(|h| h.send(&c))
    }

    /// Rows of the page left above an open field.
    fn room(t: &Theme) -> i32 {
        t.m.height - t.m.hint_h - Browser::sheet_h(t)
    }

    fn sheet_h(t: &Theme) -> i32 {
        t.m.field_label_h + t.m.field_h + 2 * t.m.margin_v
    }

    fn start_helper(&mut self, cx: &mut Cx) {
        if self.helper.is_some() {
            return;
        }
        self.clear_uploads(cx);
        let profile = Profile {
            dir: self.web_dir(cx),
            downloads: self.downloads(),
        };
        let px = (self.screen.0 * self.screen.1) as usize;
        match Helper::start(&self.source, px.max(SCREEN_PX), &profile) {
            Ok(h) => {
                self.watch = Some(cx.watch(h.fd()));
                if let Some(pid) = h.pid() {
                    cx.adopt(pid);
                }
                self.helper = Some(h);
                self.missing = false;
                self.send(Cmd::Hello {
                    w: self.screen.0 as u16,
                    h: self.screen.1 as u16,
                    room: Browser::room(cx.theme()) as u16,
                });
                if self.size != SIZE_100 {
                    self.send(Cmd::TextSize(SIZES[self.size]));
                }
                if !self.wrap {
                    self.send(Cmd::Wrap(false));
                }
                if self.phones {
                    self.send(Cmd::Phones(true));
                }
                for l in Sites::ALL {
                    self.send_sites(l);
                }
                (self.desktop, self.overview) = (true, true);
                // It starts with an empty page, and no tab.
                self.from = Some(0);
            }
            Err(e) => {
                eprintln!("gh0st-browser: the helper: {e}");
                self.missing = true;
            }
        }
    }

    fn web_dir(&self, cx: &Cx) -> PathBuf {
        let d = self.dir.clone().unwrap_or_else(|| cx.data_dir());
        d.join("web")
    }

    fn send_sites(&self, l: Sites) {
        let mut all = self.store.sites(l).to_vec();
        all.extend(self.private_sites[l as usize].iter().cloned());
        self.send(Cmd::Sites(l, all));
    }

    /// The site in front is in this list.
    fn listed(&self, l: Sites) -> bool {
        let site = address::host(&self.doc.url);
        let has = |all: &[String]| all.iter().any(|s| s == site);
        has(self.store.sites(l)) || has(&self.private_sites[l as usize])
    }

    /// Puts the site in front in a list, or takes it out, and loads its
    /// page again.
    /// The site in front is as on a phone.
    fn phone(&self) -> bool {
        self.listed(Sites::Phone) || self.phones && !self.listed(Sites::Wide)
    }

    fn set_phone(&mut self, on: bool, cx: &mut Cx) {
        self.set_site(Sites::Phone, on && !self.phones);
        self.set_site(Sites::Wide, !on && self.phones);
        self.load_again(cx);
        cx.toast(if on { "Mobile site" } else { "Desktop site" });
    }

    fn list(&mut self, l: Sites, on: bool, cx: &mut Cx) {
        self.set_site(l, on);
        self.load_again(cx);
    }

    fn set_site(&mut self, l: Sites, on: bool) {
        if on == self.listed(l) {
            return;
        }
        let site = address::host(&self.doc.url).to_string();
        let private = self.tabs.now().private;
        if private {
            list_site(&mut self.private_sites[l as usize], &site, on);
        }
        // Nothing of a private tab is written: it can only take away what
        // another tab wrote.
        if !private || (!on && self.store.sites(l).contains(&site)) {
            self.store.set_site(l, &site, on);
        }
        self.spot = None;
        self.send_sites(l);
    }

    fn load_again(&mut self, cx: &mut Cx) {
        if self.helper.is_none() {
            let u = self.doc.url.clone();
            return self.open(&u, cx);
        }
        self.doc.crashed = None;
        self.doc.load = self.send(Cmd::Reload).then_some(0);
    }

    /// The theme as Reader's page takes it.
    fn look_of(t: &Theme) -> Look {
        let name = |c| {
            let [r, g, b] = gh0st_ui::color::to_rgb8(c);
            format!("#{r:02x}{g:02x}{b:02x}")
        };
        Look {
            dark: gh0st_ui::color::luminance(t.c.bg) < 0.5,
            colours: [t.c.bg, t.c.fg, t.c.muted, t.c.accent].map(name),
        }
    }

    /// For the next run. With recent things off, there is nothing to find.
    fn save_tabs(&self, cx: &Cx) {
        let all = self.tabs.all();
        self.store
            .save_tabs(if cx.remembers_recent() { all } else { &[] });
    }

    /// The helper ended. The page's address stays, to open again.
    fn gone(&mut self, cx: &mut Cx) {
        if let Some(w) = self.watch.take() {
            cx.unwatch(w);
        }
        if self.helper.take().is_none() {
            return;
        }
        self.doc.full = false;
        cx.keep_awake(false);
        self.typing = None;
        self.asks = Asks::default();
        self.finding = None;
        self.doc.asleep = true;
        self.jumps.clear();
        self.stale = 0;
        self.spot = None;
        self.doc.load = None;
        self.halt(cx);
        if !self.doc.url.is_empty() {
            self.doc.crashed = Some(false);
        }
        cx.redraw();
    }

    fn open(&mut self, url: &str, cx: &mut Cx) {
        self.start_helper(cx);
        self.view = View::Web;
        self.doc.url = url.to_string();
        self.doc.title.clear();
        self.doc.fail = None;
        self.doc.crashed = None;
        self.show_bars(true);
        self.typing = None;
        self.finding = None;
        self.doc.asleep = false;
        let t = self.tabs.now_mut();
        (t.url, t.title) = (url.to_string(), String::new());
        let (to, private) = (t.id, t.private);
        if let Some(from) = self.from.take() {
            self.send(Cmd::Tab {
                from,
                to,
                private,
                url: String::new(),
            });
        }
        self.doc.load = self.send(Cmd::Open(url.to_string())).then_some(0);
    }

    /// Lets go of the page: the helper keeps its place and ends, and its
    /// last picture stays. It loads again when it is looked at.
    /// False when it can't.
    fn sleep(&mut self, cx: &mut Cx) -> bool {
        if self.helper.is_none() || self.doc.asleep || self.asks.saving().is_some() {
            return false;
        }
        self.send(Cmd::Sleep(self.tabs.now().id));
        if let Some(w) = self.watch.take() {
            cx.unwatch(w);
        }
        self.helper = None;
        self.doc.full = false;
        cx.keep_awake(false);
        self.typing = None;
        self.asks = Asks::default();
        self.finding = None;
        self.jumps.clear();
        self.stale = 0;
        self.spot = None;
        self.doc.load = None;
        self.doc.asleep = true;
        self.halt(cx);
        true
    }

    /// Opens the address field, with the page's address in it to copy or
    /// change only when asked for.
    fn go(&mut self, cx: &mut Cx) {
        self.halt(cx);
        self.view = View::Go;
        self.entry.set("");
        self.look_up();
    }

    fn look_up(&mut self) {
        self.found = self.store.find(self.entry.text(), FOUND);
        self.list = List::new();
        self.list.set_len(self.rows());
    }

    fn typed(&self) -> bool {
        !self.entry.text().trim().is_empty()
    }

    /// Rows under the field: what was typed, then what it finds.
    fn rows(&self) -> usize {
        self.found.len() + self.typed() as usize
    }

    /// The address row `i` opens.
    fn row_url(&self, i: usize) -> Option<String> {
        let n = self.typed() as usize;
        if i < n {
            let t = self.entry.text();
            return Some(address::url_of(t).unwrap_or_else(|| self.engine.search(t)));
        }
        self.found.get(i - n).map(|h| h.url.clone())
    }

    fn go_key(&mut self, key: Key, cx: &mut Cx) {
        match key {
            Key::Enter => {
                if let Some(u) = self.row_url(self.list.selected()) {
                    self.open(&u, cx);
                }
            }
            // The row's address into the field, to change it.
            Key::Tab => {
                if let Some(u) = self.row_url(self.list.selected()) {
                    self.entry.set(address::short(&u));
                    self.look_up();
                }
            }
            Key::Up | Key::Down => {
                self.list.key(key);
            }
            _ => {
                if self.entry.key(key) == Some(Edit::Changed) {
                    self.look_up();
                }
            }
        }
    }

    fn typing_key(&mut self, key: Key, cx: &mut Cx) {
        let Some(t) = &mut self.typing else {
            return;
        };
        let id = t.field.id;
        // Its text is on the way: a letter now would be written over.
        if !t.ready {
            return;
        }
        if t.is_long() {
            if t.long.key(key) == Some(Edit::Changed) {
                let set = t.sent();
                self.send(set);
            }
            return;
        }
        match key {
            Key::Other(k) if k == gh0st_app::codes::LEFTALT || k == gh0st_app::codes::RIGHTALT => {
                if t.field.kind == FieldKind::Password {
                    let masked = t.line.is_masked();
                    t.line.reveal(masked);
                }
            }
            Key::Tab => {
                self.typed_login();
                self.send(Cmd::Next(id));
            }
            // A page's own list under its field: the keys go there.
            Key::Up => {
                self.send(Cmd::Key("Up".into()));
            }
            Key::Down => {
                self.send(Cmd::Key("Down".into()));
            }
            _ => match t.line.key(key) {
                Some(Edit::Changed) => {
                    let set = t.sent();
                    self.send(set);
                }
                Some(Edit::Submit) => {
                    self.typed_login();
                    self.send(Cmd::Go(id));
                    self.typing = None;
                    cx.redraw();
                }
                _ => {}
            },
        }
    }

    fn typing_done(&mut self, cx: &Cx) {
        self.typed_login();
        if let Some(t) = self.typing.take() {
            self.send(Cmd::Done(t.field.id));
            self.point(t.field.at, cx);
            self.spot = None;
        }
    }

    fn show_bars(&mut self, on: bool) {
        self.bars = on;
        self.away = 0;
    }

    /// The page scrolled `dy` rows: the bars leave on the way down and
    /// come back on the way up.
    fn scrolled(&mut self, dy: i32) {
        if dy == 0 {
            return;
        }
        if (dy > 0) != (self.away > 0) {
            self.away = 0;
        }
        self.away += dy;
        if self.away > AWAY && self.doc.y > AWAY {
            self.show_bars(false);
        } else if self.away < -AWAY || self.doc.y == 0 {
            self.show_bars(true);
        }
    }

    /// How far down the page is drawn: at its top the bar is above it, not
    /// over it, and scrolling takes it under.
    fn drop(&self, t: &Theme) -> i32 {
        if self.bars && !self.doc.full && self.typing.is_none() {
            (t.m.bar_h - self.doc.y).max(0)
        } else {
            0
        }
    }

    /// A place on the screen as one on the page.
    fn on_page(&self, cx: &Cx) -> (i32, i32) {
        let (x, y) = self.cursor.at();
        (x, (y - self.drop(cx.theme())).max(0))
    }

    /// The size of the frame over a whole page: the part one screen shows.
    fn frame_size(&self) -> (i32, i32) {
        (self.screen.0 / WIDE, self.screen.1 / WIDE)
    }

    /// The page's part of the screen, clear of the bars.
    fn clear(&self, t: &Theme) -> Rect {
        let (w, h) = self.screen;
        if self.bars {
            Rect::new(0, t.m.bar_h, w, h - t.m.bar_h - t.m.hint_h)
        } else {
            Rect::new(0, 0, w, h)
        }
    }

    /// Around the cursor, and all of it in sight.
    fn frame(&self, t: &Theme) -> Rect {
        let ((x, y), (w, h), r) = (self.cursor.at(), self.frame_size(), self.clear(t));
        Rect::new(
            (x - w / 2).clamp(r.x, r.right() - w),
            (y - h / 2).clamp(r.y, r.bottom() - h),
            w,
            h,
        )
    }

    /// A new page: the cursor waits at its top, with the frame at the left,
    /// where pages begin, or where a tap down finds the first link.
    fn arrive(&mut self, cx: &Cx) {
        self.spot = None;
        if !self.mouse && !self.cursor.any() {
            let m = &cx.theme().m;
            let (x, y) = if self.overview {
                let (w, h) = self.frame_size();
                (w / 2, h / 2)
            } else {
                (self.screen.0 / 2, m.margin_v)
            };
            self.cursor.put(x, m.bar_h + y);
        }
    }

    /// The pointer to the middle of a place on the page.
    fn point(&mut self, p: Place, cx: &Cx) {
        let y = p.y + p.h / 2 + self.drop(cx.theme());
        self.cursor.put(p.x + p.w / 2, y);
    }

    fn scroll(&mut self, dx: i32, dy: i32) {
        self.move_page(dx, dy, Cmd::Scroll(dx, dy));
    }

    fn move_page(&mut self, dx: i32, dy: i32, how: Cmd) {
        // At the end the bars leave too, or a short page keeps its foot
        // under them.
        if dy > 0 && self.doc.y >= self.doc.max && self.shows() {
            self.show_bars(false);
        } else if dy < 0 && self.doc.y == 0 {
            self.show_bars(true);
        }
        if dx != 0 || dy != 0 {
            self.spot = None;
            self.forget_jumps();
            self.send(how);
        }
    }

    /// Something else moved the page: the answer on its way is for a place
    /// that is gone.
    fn forget_jumps(&mut self) {
        if !self.jumps.is_empty() {
            self.jumps.clear();
            self.stale += 1;
        }
    }

    fn ask_jump(&mut self, cx: &Cx) {
        if let Some(d) = self.jumps.front() {
            let (x, y) = self.on_page(cx);
            if !self.send(Cmd::Jump(*d, x, y)) {
                self.jumps.clear();
            }
        }
    }

    fn landed(&mut self, spot: Option<(Spot, Place)>, cx: &mut Cx) {
        if self.stale > 0 {
            self.stale -= 1;
            return;
        }
        let Some(d) = self.jumps.pop_front() else {
            return;
        };
        match spot {
            Some((k, p)) => {
                self.point(p, cx);
                self.spot = Some((k, p));
            }
            None => {
                let (dx, dy) = d.unit();
                self.jumps.clear();
                self.scroll(dx * NUDGE, dy * NUDGE);
            }
        }
        self.ask_jump(cx);
        cx.redraw();
    }

    /// Ends a glide: a dialog came, or the app went behind.
    fn halt(&mut self, cx: &mut Cx) {
        self.cursor.stop();
        (self.pull, self.push) = (None, None);
        if let Some(t) = self.glide.take() {
            cx.cancel(t);
        }
    }

    fn arrow(&mut self, d: Dir, cx: &mut Cx) {
        if self.push.is_some() {
            self.halt(cx);
        }
        (self.mouse, self.finger) = (false, false);
        if !self.cursor.press(d) || self.cursor.gliding() {
            return;
        }
        self.spot = None;
        self.forget_jumps();
        self.cursor.within(self.clear(cx.theme()));
        let (dx, dy) = d.unit();
        let past = self.cursor.step_by(dx * cursor::STEP, dy * cursor::STEP);
        if past != (0, 0) {
            let dx = if self.overview { 0 } else { dx };
            self.scroll(dx * NUDGE, dy * NUDGE);
        }
        if self.glide.is_none() {
            self.glide = Some(cx.after(cursor::HOLD_MS));
        }
    }

    /// To the next link down the page.
    fn next_link(&mut self, cx: &mut Cx) {
        if self.jumps.len() < JUMPS && self.shows() {
            self.jumps.push_back(Dir::Down);
            if self.jumps.len() == 1 {
                self.ask_jump(cx);
            }
        }
    }

    fn click(&mut self, cx: &mut Cx) {
        let (x, y) = self.on_page(cx);
        if self.overview {
            self.look(true, cx);
        } else {
            self.send(Cmd::Click(x, y));
        }
        cx.redraw();
    }

    /// What is in the frame gets all of the screen, or the page's whole
    /// width does.
    fn look(&mut self, close: bool, cx: &mut Cx) {
        let (x, y) = self.on_page(cx);
        let r = self.frame(cx.theme());
        let from = (r.x, r.y - self.drop(cx.theme()));
        self.overview = !close;
        self.spot = None;
        self.forget_jumps();
        self.aim = self.cursor.at();
        self.send(Cmd::Look { close, x, y, from });
        self.show_bars(!close);
    }

    fn zoom(&mut self, up: bool, cx: &mut Cx) {
        if !self.shows() {
            return;
        }
        if self.desktop {
            if self.overview == up {
                self.look(up, cx);
            }
            return;
        }
        let to = if up {
            (self.size + 1).min(SIZES.len() - 1)
        } else {
            self.size.saturating_sub(1)
        };
        if to != self.size {
            self.size = to;
            self.spot = None;
            let pc = SIZES[to];
            cx.settings().set_int(SIZE_KEY, pc as i64);
            self.send(Cmd::TextSize(pc));
            cx.toast(&format!("Text {pc}%"));
        }
    }

    fn event(&mut self, e: Event, cx: &mut Cx) {
        match e {
            Event::Hello { version, .. } => {
                if version != VERSION {
                    eprintln!("gh0st-browser: the helper speaks version {version}");
                }
            }
            Event::Frame { slot, seq } => {
                if let Some(h) = &self.helper
                    && self.px.read_into(h.ring(), slot, seq)
                {
                    self.doc.drawn = true;
                    self.doc.whole = !self.doc.close;
                    if self.view == View::Web {
                        cx.redraw();
                    }
                }
                return;
            }
            Event::Url(u) => {
                if u != self.doc.url {
                    self.doc.title.clear();
                }
                let t = self.tabs.now_mut();
                if t.url != u {
                    t.title.clear();
                    t.url.clone_from(&u);
                }
                self.doc.url = u;
                self.finding = None;
                self.doc.fail = None;
                self.doc.crashed = None;
                (self.doc.media, self.doc.full) = (false, false);
                cx.keep_awake(false);
                self.typing = None;
                self.spot = None;
                self.forget_jumps();
                self.show_bars(true);
            }
            Event::Title(t) => {
                self.tabs.now_mut().title.clone_from(&t);
                self.doc.title = t;
            }
            Event::Load(p) => {
                let done = p.is_none() && self.doc.load.is_some();
                self.doc.load = p;
                let keep = cx.remembers_recent() && !self.tabs.now().private;
                if done && self.doc.fail.is_none() && keep {
                    self.store.visited(&self.doc.url, &self.doc.title);
                }
                if done {
                    self.save_tabs(cx);
                    self.offer_login(true, cx);
                }
            }
            Event::Nav { back, forward } => {
                self.doc.back = back;
                self.doc.forward = forward;
            }
            Event::Fail(f, why) => {
                eprintln!("gh0st-browser: the page: {why}");
                self.doc.fail = Some(f);
                self.doc.load = None;
                self.show_bars(true);
            }
            Event::At {
                y,
                max,
                x,
                max_x,
                close,
            } => {
                let (dx, dy) = (x - self.doc.x, y - self.doc.y);
                (self.doc.x, self.doc.max_x) = (x, max_x);
                (self.doc.y, self.doc.max) = (y, max);
                // At another zoom the numbers are others, and nothing moved.
                if close != self.doc.close {
                    self.doc.close = close;
                    self.overview = self.desktop && !close;
                } else if (dx, dy) != (0, 0) {
                    self.spot = None;
                    self.scrolled(dy);
                    if let Some(t) = self.mark.take() {
                        cx.cancel(t);
                    }
                    self.mark = Some(cx.after(MARK_MS));
                }
            }
            Event::Point(x, y) => {
                // The arrows may have moved it on since.
                let to = (x, y + self.drop(cx.theme()));
                let was = std::mem::replace(&mut self.aim, to);
                let ((x, y), (w, h)) = (self.cursor.at(), self.screen);
                self.cursor.put(
                    (x + to.0 - was.0).clamp(0, w - 1),
                    (y + to.1 - was.1).clamp(0, h - 1),
                );
            }
            Event::Spot(s) => self.landed(s, cx),
            Event::Field(f) => {
                self.halt(cx);
                self.spot = None;
                self.typing = Some(Typing::new(f));
            }
            Event::Value {
                id,
                rev,
                more,
                text,
            } => {
                if let Some(t) = &mut self.typing
                    && t.field.id == id
                {
                    t.parts.push_str(&text);
                    if !more {
                        let first = !t.ready;
                        let s = std::mem::take(&mut t.parts);
                        // An answer to an older text: a newer one is on
                        // its way there.
                        if !t.ready || (rev == t.rev && t.text() != s) {
                            t.set(&s);
                        }
                        t.ready = true;
                        if first {
                            self.fill(true, cx);
                        }
                    }
                }
            }
            Event::Gone(id) => {
                if self.typing.as_ref().is_some_and(|t| t.field.id == id) {
                    self.typing = None;
                }
            }
            Event::Secure(s) => {
                self.doc.secure = s;
                self.arrive(cx);
            }
            Event::Ask {
                id,
                kind,
                host,
                text,
                value,
            } => {
                self.halt(cx);
                self.asked(
                    Ask {
                        id,
                        kind,
                        host,
                        text,
                        value,
                    },
                    cx,
                );
            }
            Event::Choice { id, n } => {
                self.halt(cx);
                self.choice(id, n);
            }
            Event::Item { id, n, now, text } => self.item(id, n, now, text, cx),
            Event::Unpick(id) => self.unpick(id),
            Event::Upload { id, many, types } => {
                self.halt(cx);
                self.upload(id, many, types, cx);
            }
            Event::Download { id, got } => self.got(id, got, cx),
            Event::Found(n) => self.found_in_page(n, cx),
            Event::Link(u) => self.link(&u, cx),
            Event::Other(w) => cx.toast(&format!("No app here opens {w} links")),
            Event::Desktop(on) => {
                self.desktop = on;
                self.overview = on;
                self.spot = None;
            }
            Event::Reader(Some(on)) => self.doc.reader = on,
            Event::Reader(None) => cx.toast("No article on this page"),
            Event::Media { has, plays } => {
                self.doc.media = has;
                cx.keep_awake(plays);
            }
            Event::Full(on) => {
                self.doc.full = on;
                if on {
                    cx.toast("Esc leaves full screen");
                }
                self.spot = None;
                self.halt(cx);
            }
            Event::Clip(u) => {
                if u.is_empty() {
                    cx.toast("This one plays only here");
                } else {
                    self.asks.for_media = true;
                    self.send(Cmd::Save(u));
                }
            }
            Event::Crashed { memory } => {
                self.asks.forget();
                self.finding = None;
                self.doc.full = false;
                cx.keep_awake(false);
                self.doc.crashed = Some(memory);
                self.doc.load = None;
                self.typing = None;
                self.forget_jumps();
                self.spot = None;
                self.show_bars(true);
            }
        }
        if self.view == View::Web {
            cx.redraw();
        }
    }

    fn typing_long(&self) -> bool {
        self.typing.as_ref().is_some_and(Typing::is_long)
    }

    /// The page goes on that way, off the screen's side.
    fn goes_on(&self, d: Dir) -> bool {
        match d {
            Dir::Left => self.doc.x > 0,
            Dir::Right => self.doc.x < self.doc.max_x,
            _ => false,
        }
    }

    /// A mouse against the screen's side moves the page that way, as a
    /// held arrow does. A wheel only goes up and down.
    fn lean(&mut self, cx: &mut Cx) {
        let d = match self.cursor.at().0 {
            0 => Some(Dir::Left),
            x if x >= self.screen.0 - 1 => Some(Dir::Right),
            _ => None,
        };
        let d = d.filter(|d| self.goes_on(*d));
        if d == self.push {
            return;
        }
        self.halt(cx);
        if let Some(way) = d {
            self.push = d;
            self.cursor.press(way);
            self.cursor.glide();
            self.ticked = gh0st_app::rt::now_ms();
            self.glide = Some(cx.every(cursor::FRAME_MS));
        }
    }

    fn reload(&mut self, cx: &mut Cx) {
        if self.doc.load.is_some() {
            self.send(Cmd::Stop);
        } else if self.doc.asleep {
            self.show_page(cx);
        } else if self.helper.is_none() || self.doc.fail.is_some() {
            let u = self.doc.url.clone();
            self.open(&u, cx);
        } else {
            self.load_again(cx);
        }
    }

    fn found_in_page(&mut self, n: u32, cx: &mut Cx) {
        if self.finding.is_none() {
            return;
        }
        if n == 0 {
            self.end_find();
            cx.toast("Not found");
        } else {
            cx.toast(&format!("{n} found"));
        }
    }

    fn end_find(&mut self) {
        if self.finding.take().is_some() {
            self.send(Cmd::Find(String::new()));
        }
    }

    /// Where the link under the pointer goes.
    fn link(&mut self, url: &str, cx: &mut Cx) {
        if !address::is_web(url) {
            cx.toast("No link here");
        } else if self.copying {
            cx.copy(url.as_bytes());
            cx.toast("Link copied");
        } else {
            self.new_tab(self.tabs.now().private, Some(url), cx);
        }
    }

    fn page_key(&mut self, key: Key) {
        let name = match key {
            Key::Up => "Up".into(),
            Key::Down => "Down".into(),
            Key::Left => "Left".into(),
            Key::Right => "Right".into(),
            Key::Enter => "Return".into(),
            Key::Backspace => "BackSpace".into(),
            Key::Delete => "Delete".into(),
            Key::Tab => "Tab".into(),
            Key::Char(c) => c.to_string(),
            _ => return,
        };
        self.send(Cmd::Key(name));
    }

    /// The page can be read: nothing went wrong, and there is a picture.
    fn shows(&self) -> bool {
        self.doc.drawn && self.doc.fail.is_none() && self.doc.crashed.is_none() && !self.missing
    }

    fn draw_go(&self, ui: &mut Ui) {
        ui.field(&self.entry, "Search or type an address", true);
        if self.rows() == 0 {
            ui.note("Pages you visit and bookmark show here.");
            return;
        }
        let typed = self.entry.text().trim();
        let to = address::url_of(typed);
        let search = self.engine.name;
        let mut rows = Vec::with_capacity(self.rows());
        if self.typed() {
            rows.push(match &to {
                Some(u) => Row::info(address::short(u), "Open").icon("globe").plain(),
                None => Row::info(typed, search).icon("search").plain(),
            });
        }
        for h in &self.found {
            let name = if h.title.is_empty() {
                address::short(&h.url)
            } else {
                &h.title
            };
            let icon = if h.marked { "pin" } else { "clock" };
            rows.push(Row::info(name, address::site(&h.url)).icon(icon).plain());
        }
        ui.list(&self.list, &rows);
    }

    fn draw_web(&self, ui: &mut Ui) {
        let t = *ui.theme();
        if !self.shows() {
            self.draw_trouble(ui);
            return;
        }
        let area = ui.area();
        let typing = self.typing.as_ref();
        let c = ui.canvas();
        let page = Rect::new(area.x, area.y + self.drop(&t), area.w, area.h);
        self.px.draw(c, page);
        match typing {
            Some(f) => self.draw_sheet(ui, &t, f),
            None if self.doc.full => {}
            None => {
                self.draw_cursor(c, &t);
                self.draw_marks(c, &t);
            }
        }
    }

    /// Why there is no page: under the top bar and over the chips.
    fn draw_trouble(&self, ui: &mut Ui) {
        let t = *ui.theme();
        let a = ui.area();
        let r = Rect::new(a.x, a.y + t.m.bar_h, a.w, a.h - t.m.bar_h - t.m.hint_h);
        let site = address::site(&self.doc.url).to_string();
        ui.canvas().clear(a, t.c.bg);
        let bad = Some(Tone::Warning);
        let again = [("r", "try again"), ("Esc", "back")];
        let lite = [("Enter", "open in Lite"), ("r", "try again")];
        ui.region(r, |ui| {
            if self.missing {
                ui.notice(
                    "triangle-alert",
                    bad,
                    "The web engine isn't installed",
                    "",
                    &[],
                );
            } else if let Some(memory) = self.doc.crashed {
                let (why, note) = if memory {
                    ("Out of memory", "This page needs more than there is.")
                } else {
                    ("The page stopped", "Something on it went wrong.")
                };
                let keys = if self.listed(Sites::Lite) {
                    again
                } else {
                    lite
                };
                ui.notice("triangle-alert", bad, why, note, &keys);
            } else if let Some(f) = self.doc.fail {
                let icon = match f {
                    Fail::Offline => "wifi-off",
                    Fail::Unsafe => "shield",
                    _ => "triangle-alert",
                };
                ui.notice(icon, bad, f.says(), f.note(), &again);
            } else {
                ui.message("globe", &format!("Loading {site}"));
            }
        });
        self.draw_load(ui.canvas(), &t);
    }

    fn draw_cursor(&self, c: &mut Canvas, t: &Theme) {
        if let Some((_, p)) = self.spot {
            let r = Rect::new(p.x - 3, p.y - 2 + self.drop(t), p.w + 6, p.h + 4);
            // Two lines, so one of them shows on any page.
            c.stroke_round_rect(r, t.m.radius_small, t.c.accent);
            let r = Rect::new(r.x - 1, r.y - 1, r.w + 2, r.h + 2);
            c.stroke_round_rect(r, t.m.radius_small + 1, t.c.accent);
            let r = Rect::new(r.x - 1, r.y - 1, r.w + 2, r.h + 2);
            c.stroke_round_rect(r, t.m.radius_small + 2, t.c.bg);
        }
        // A page that is waking may still show close up.
        if self.overview && self.doc.whole {
            let r = self.frame(t);
            for i in 0..FRAME_W {
                let r = Rect::new(r.x + i, r.y + i, r.w - 2 * i, r.h - 2 * i);
                c.stroke_round_rect(r, t.m.radius_small + 1 - i, t.c.accent);
            }
        }
    }

    fn draw_marks(&self, c: &mut Canvas, t: &Theme) {
        self.draw_load(c, t);
        let s = c.bounds();
        // Where a mark starts on a side `n` long, and how long it is.
        let mark = |n: i32, at: i32, max: i32| {
            let n = n as i64;
            let len = (n * n / (max as i64 + n)).max(14);
            let from = (n - len) * at.min(max) as i64 / max as i64;
            (from as i32, len as i32)
        };
        if self.mark.is_some() && self.doc.max > 0 {
            let (y, h) = mark(s.h, self.doc.y, self.doc.max);
            c.fill(Rect::new(s.w - 4, y, 4, h), t.c.bg);
            c.fill(Rect::new(s.w - 3, y + 1, 2, h - 2), t.c.muted);
        }
        if self.mark.is_some() && self.doc.max_x > 0 {
            let (x, w) = mark(s.w, self.doc.x, self.doc.max_x);
            c.fill(Rect::new(x, s.h - 4, w, 4), t.c.bg);
            c.fill(Rect::new(x + 1, s.h - 3, w - 2, 2), t.c.muted);
        }
    }

    /// How far the page has loaded: a line under the top bar, or at the
    /// top while the bars are away.
    fn draw_load(&self, c: &mut Canvas, t: &Theme) {
        let Some(p) = self.doc.load else {
            return;
        };
        let y = if self.bars { t.m.bar_h } else { 0 };
        let w = t.m.width * p.max(4) as i32 / 100;
        c.fill(Rect::new(0, y, t.m.width, 2), t.c.bg);
        c.fill(Rect::new(0, y, w, 2), t.c.accent);
    }

    /// An open field at the foot of the screen, over the hints.
    fn draw_sheet(&self, ui: &mut Ui, t: &Theme, f: &Typing) {
        let h = Browser::sheet_h(t);
        let r = Rect::new(0, Browser::room(t), t.m.width, h);
        let c = ui.canvas();
        c.fill(r, t.c.surface);
        c.fill(Rect::new(0, r.y, r.w, 1), t.c.border);
        let label = Rect::new(
            t.m.margin,
            r.y + t.m.margin_v,
            r.w - 2 * t.m.margin,
            t.m.field_label_h,
        );
        widgets::text_in(c, t.f.small, label, f.name(), t.c.muted);
        let hint = if f.ready { &f.field.hint } else { "" };
        let field = Rect::new(label.x, label.bottom(), label.w, t.m.field_h);
        let hint = match f.field.kind.pattern() {
            Some(p) if hint.is_empty() => p,
            _ => hint,
        };
        let (text, masked) = (f.line.text(), f.line.is_masked());
        widgets::text_field(c, t, field, text, masked, Some(f.line.caret()), hint);
    }
}

fn dir(key: Key) -> Option<Dir> {
    Some(match key {
        Key::Left => Dir::Left,
        Key::Right => Dir::Right,
        Key::Up => Dir::Up,
        Key::Down => Dir::Down,
        _ => return None,
    })
}

impl Page for Browser {
    fn title(&self) -> &str {
        if let Some(t) = self.typing.as_ref().filter(|t| t.is_long()) {
            return t.name();
        }
        match self.view {
            View::Web if !self.doc.url.is_empty() => address::site(&self.doc.url),
            View::Tabs => "Tabs",
            _ => "Browser",
        }
    }

    fn context(&self) -> Option<&str> {
        let long = self.typing_long();
        (self.view == View::Web && !long && !self.doc.title.is_empty()).then_some(&self.doc.title)
    }

    fn icon(&self) -> &str {
        match self.view {
            View::Web if self.doc.reader && self.shows() => "file-text",
            View::Web if self.doc.secure && self.shows() => "lock",
            _ => "globe",
        }
    }

    fn about(&self) -> &str {
        if self.doc.full {
            return "Left and Right go ten seconds back and on. Esc leaves full screen.";
        }
        if self.desktop && self.view == View::Web && self.shows() {
            return if self.overview {
                "The frame is what the screen will show. Move it with the \
                 arrows or a mouse, and past an edge the page scrolls. Enter \
                 or 7 zooms in to it. p changes between the desktop and the \
                 mobile site."
            } else {
                "The arrows or a mouse move the pointer, and past an edge \
                 the page moves. Tab goes to the next link. Enter opens \
                 what is under the pointer, or lets you type into a field. \
                 Esc or 5 shows the whole page."
            };
        }
        "The arrows or a mouse move the pointer, and past an edge the page \
         scrolls. Tab goes to the next link. Enter opens what is under the \
         pointer, and on a field lets you type into it. p changes between \
         the desktop and the mobile site."
    }

    fn status(&self) -> Option<(&str, Tone)> {
        if let Some(part) = self.asks.saving() {
            return Some((part, Tone::Info));
        }
        let plain = self.view == View::Web && self.shows() && !self.doc.secure;
        (plain && self.doc.load.is_none()).then_some(("Not secure", Tone::Warning))
    }

    fn typing(&self) -> bool {
        self.view == View::Go || self.typing.is_some() || self.keys
    }

    fn esc_menu(&self) -> bool {
        self.view == View::Go
    }

    fn can_back(&self) -> bool {
        match self.view {
            View::Go => !self.doc.url.is_empty() || self.typed(),
            View::Web | View::Tabs => true,
        }
    }

    fn frame_ms(&self) -> u64 {
        16
    }

    fn bars(&self) -> Bars {
        if self.view == View::Go {
            return Bars::top().hints([("Enter", "go"), ("Tab", "edit"), ("Esc", "back")]);
        }
        if self.view == View::Tabs {
            let full = self.tabs.full();
            return Bars::top()
                .chip(5, Chip::new("plus", "").runs(NEW_TAB).disabled(full))
                .chip(6, Chip::new("eye-off", "").runs(PRIVATE_TAB).disabled(full))
                .chip(7, Chip::new("x", "").runs(CLOSE_TAB));
        }
        if self.keys || self.doc.full {
            return Bars::top().float().hidden(true);
        }
        if self.finding.is_some() && self.typing.is_none() {
            return Bars::top()
                .float()
                .chip(5, Chip::new("chevron-up", "").runs(PREVIOUS))
                .chip(6, Chip::new("search", "").runs(FIND))
                .chip(7, Chip::new("chevron-down", "").runs(CLICK));
        }
        if let Some(t) = &self.typing {
            if t.is_long() {
                return Bars::top().hints([("Esc", "done")]);
            }
            // Four don't fit: Esc needs no telling, Alt does.
            let mut h = vec![("Enter", "go")];
            if t.field.more {
                h.push(("Tab", "next"));
            }
            if t.field.kind == FieldKind::Password {
                h.push(("Alt", if t.line.is_masked() { "show" } else { "hide" }));
            } else {
                h.push(("Esc", "done"));
            }
            return Bars::actions().over().hints(h);
        }
        let (least, most) = if !self.shows() {
            (true, true)
        } else if self.desktop {
            (self.overview, !self.overview)
        } else {
            (self.size == 0, self.size == SIZES.len() - 1)
        };
        Bars::top()
            .float()
            .hidden(!self.bars && self.shows())
            .chip(5, Chip::new("zoom-out", "").runs(OUT).disabled(least))
            .chip(6, Chip::new("search", "").runs(GO))
            .chip(7, Chip::new("zoom-in", "").runs(IN).disabled(most))
    }

    fn commands(&self, c: &mut Commands) {
        let engines = address::ENGINES.map(|e| e.name);
        let engine = Command::choice(ENGINE, "Search with", self.engine.name).options(engines);
        if self.view == View::Tabs {
            let some = !self.tabs.full();
            c.add(Command::action(NEW_TAB, "New tab").keys("n").enabled(some));
            c.add(
                Command::action(PRIVATE_TAB, "New private tab")
                    .keys("p")
                    .enabled(some),
            );
            c.add(Command::action(CLOSE_TAB, "Close tab"));
            return;
        }
        if self.view == View::Go {
            c.add(Command::action(TABS, "Tabs"));
            c.add(engine);
            c.add(
                Command::action(FORGET, "Clear history")
                    .confirm()
                    .enabled(!self.store.visits().is_empty()),
            );
            return;
        }
        if self.keys {
            return;
        }
        if self.typing.is_some() {
            c.add(
                Command::action(LONG_DONE, "Done")
                    .keys("Ctrl+Enter")
                    .keys_only(),
            );
            return;
        }
        if self.doc.full {
            c.add(Command::action(PLAY, "Play or pause").keys("Enter Space k"));
            c.add(Command::action(FULL, "Leave full screen").keys("s"));
            return;
        }
        let click = if self.finding.is_some() {
            "Next match"
        } else {
            "Open what is under the pointer"
        };
        c.add(Command::action(GO, "Search or address").keys("/ 6"));
        c.add(Command::action(CLICK, click).keys("Enter").keys_only());
        c.add(
            Command::action(NEXT_LINK, "Next link")
                .keys("Tab")
                .keys_only(),
        );
        c.add(Command::action(PREVIOUS, "Match before").keys_only());
        c.add(
            Command::action(PAGE_DOWN, "Page down")
                .keys("Space PgDn")
                .keys_only()
                .repeats(),
        );
        c.add(
            Command::action(PAGE_UP, "Page up")
                .keys("w PgUp")
                .keys_only()
                .repeats(),
        );
        c.add(
            Command::action(TOP, "Top of the page")
                .keys("Home")
                .keys_only(),
        );
        c.add(
            Command::action(END, "End of the page")
                .keys("End")
                .keys_only(),
        );
        c.add(Command::action(OUT, "Zoom out").keys_only());
        c.add(Command::action(IN, "Zoom in").keys_only());
        let r = if self.doc.load.is_some() {
            "Stop loading"
        } else {
            "Reload"
        };
        c.add(Command::action(RELOAD, r).keys("r"));
        c.add(
            Command::action(FORWARD, "Forward")
                .keys("n")
                .enabled(self.doc.forward),
        );
        c.add(Command::toggle(BOOKMARK, "Bookmark", self.store.is_marked(&self.doc.url)).keys("b"));
        c.add(Command::toggle(PHONE, "Mobile site", self.phone()).keys("p"));
        if self.doc.media {
            c.group("Sound and video");
            c.add(Command::action(PLAY, "Play or pause").keys("k"));
            c.add(Command::action(FULL, "Full screen").keys("s"));
            c.add(Command::action(IN_MEDIA, "Save and open in Media").keys("m"));
        }
        c.group("Tabs");
        c.add(Command::action(TABS, "Tabs").keys("t"));
        c.add(Command::action(OPEN_NEW, "Open link in a new tab").keys("o"));
        c.group("Page");
        c.add(Command::action(FIND, "Find in page").keys("Ctrl+f"));
        c.add(Command::action(COPY, "Copy address"));
        c.add(Command::action(COPY_LINK, "Copy link"));
        c.add(Command::action(KEYS, "Send keys to the page"));
        c.group("Downloads");
        if self.asks.saving().is_some() {
            c.add(Command::action(STOP_SAVING, "Stop download"));
        }
        c.add(Command::action(SAVED, "Open Downloads"));
        c.group("View");
        c.add(Command::toggle(READER, "Reader", self.doc.reader).keys("v"));
        c.add(Command::toggle(LITE, "Lite", self.listed(Sites::Lite)).keys("l"));
        c.add(Command::toggle(WRAP, "Fit text to the screen", self.wrap));
        c.add(Command::toggle(
            BLOCK,
            "Block ads",
            !self.listed(Sites::Ads),
        ));
        let layout = LAYOUTS[self.phones as usize];
        c.add(
            Command::choice(OPEN_AS, "Open sites as", layout)
                .options(LAYOUTS)
                .keys("Ctrl+p"),
        );
        c.group("Search");
        c.add(engine);
    }

    fn command(&mut self, id: u32, step: Step, cx: &mut Cx) {
        let h = self.screen.1;
        if id == PICKED {
            if let Step::Nth(i) = step {
                self.chosen(Some(i));
            }
            return;
        }
        match id {
            GO => {
                self.end_find();
                self.go(cx);
            }
            CLICK if self.finding.is_some() => {
                self.send(Cmd::FindNext(true));
            }
            PREVIOUS => {
                self.send(Cmd::FindNext(false));
            }
            TABS => self.show_tabs(cx),
            NEW_TAB => self.new_tab(false, None, cx),
            PRIVATE_TAB => self.new_tab(true, None, cx),
            CLOSE_TAB => self.close_tab(self.list.selected(), cx),
            FIND => {
                self.halt(cx);
                let d = Dialog::text("Find in page", "A word on it");
                cx.ask(FIND_TEXT, d.value(&self.find_text).yes("find"));
            }
            OPEN_NEW | COPY_LINK => {
                self.copying = id == COPY_LINK;
                let (x, y) = self.on_page(cx);
                self.send(Cmd::Link(x, y));
            }
            COPY => {
                cx.copy(self.doc.url.as_bytes());
                cx.toast("Address copied");
            }
            KEYS => {
                self.keys = true;
                self.spot = None;
                cx.toast("Keys go to the page. Esc ends it.");
            }
            SAVED => {
                let d = self.downloads();
                let _ = std::fs::create_dir_all(&d);
                cx.open_file(&d);
            }
            STOP_SAVING => self.stop_saving(),
            OUT => self.zoom(false, cx),
            IN => self.zoom(true, cx),
            CLICK if self.doc.crashed.is_some() => {
                if !self.listed(Sites::Lite) {
                    self.list(Sites::Lite, true, cx);
                }
            }
            CLICK => self.click(cx),
            NEXT_LINK => self.next_link(cx),
            PAGE_DOWN => self.scroll(0, h - h / 6),
            PAGE_UP => self.scroll(0, h / 6 - h),
            TOP | END => {
                self.spot = None;
                self.forget_jumps();
                self.send(Cmd::End(id == END));
            }
            RELOAD => self.reload(cx),
            FORWARD => {
                self.send(Cmd::Forward);
            }
            BOOKMARK => {
                let on = self.store.mark(&self.doc.url, &self.doc.title);
                cx.toast(if on { "Bookmarked" } else { "Bookmark removed" });
            }
            PHONE => self.set_phone(!self.phone(), cx),
            WRAP => {
                self.wrap = !self.wrap;
                cx.settings().set_bool(WRAP_KEY, self.wrap);
                self.send(Cmd::Wrap(self.wrap));
            }
            LITE => {
                let on = !self.listed(Sites::Lite);
                self.list(Sites::Lite, on, cx);
                let says = if on {
                    "Lite: no pictures or scripts"
                } else {
                    "Lite is off for this site"
                };
                cx.toast(says);
            }
            BLOCK => {
                let ads = !self.listed(Sites::Ads);
                self.list(Sites::Ads, ads, cx);
                let says = if ads {
                    "Ads load on this site"
                } else {
                    "Ads are blocked"
                };
                cx.toast(says);
            }
            PLAY => {
                self.send(Cmd::Media(Media::Play));
            }
            FULL => {
                self.send(Cmd::Media(Media::Full));
            }
            IN_MEDIA => {
                self.send(Cmd::Media(Media::File));
            }
            READER => {
                let look = (!self.doc.reader).then(|| Browser::look_of(cx.theme()));
                self.spot = None;
                self.send(Cmd::Reader(look));
            }
            ENGINE => {
                let n = address::ENGINES.len();
                let at = address::ENGINES
                    .iter()
                    .position(|e| *e == self.engine)
                    .unwrap_or(0);
                let to = match step {
                    Step::Nth(i) => i.min(n - 1),
                    Step::Prev => (at + n - 1) % n,
                    _ => (at + 1) % n,
                };
                self.engine = address::ENGINES[to];
                cx.settings().set_str(ENGINE_KEY, self.engine.name);
            }
            OPEN_AS => {
                let was = self.phone();
                self.phones = match step {
                    Step::Nth(i) => i == 1,
                    _ => !self.phones,
                };
                cx.settings().set_bool(PHONES_KEY, self.phones);
                self.send(Cmd::Phones(self.phones));
                if was != self.phone() {
                    self.load_again(cx);
                }
            }
            FORGET => {
                self.store.forget_all();
                self.look_up();
                cx.toast("History cleared");
            }
            LONG_DONE => self.typing_done(cx),
            _ => {}
        }
    }

    fn start(&mut self, cx: &mut Cx) {
        self.screen = (cx.theme().m.width, cx.theme().m.height);
        self.cursor = Cursor::new(self.screen.0, self.screen.1);
        let name = cx.settings().get_str(ENGINE_KEY).map(str::to_string);
        self.engine = address::engine(name.as_deref().unwrap_or(""));
        if let Some(pc) = cx.settings().get_int(SIZE_KEY) {
            self.size = SIZES
                .iter()
                .position(|&s| s as i64 == pc)
                .unwrap_or(SIZE_100);
        }
        self.wrap = cx.settings().get_bool(WRAP_KEY).unwrap_or(true);
        self.phones = cx.settings().get_bool(PHONES_KEY).unwrap_or(false);
        let dir = self.dir.clone().unwrap_or_else(|| cx.data_dir());
        self.store = Store::load(dir);
        self.tabs = Tabs::from(self.store.tabs());
        let t = self.tabs.now();
        self.doc.asleep = !t.url.is_empty();
        self.doc.url.clone_from(&t.url);
        self.doc.title.clone_from(&t.title);
        self.look_up();
        // It warms up while the address is typed.
        self.start_helper(cx);
        if let Some(u) = self.first.take() {
            self.open(&u, cx);
        }
    }

    /// Addresses the app was started with, or handed while it runs.
    fn opened(&mut self, paths: &[PathBuf], cx: &mut Cx) {
        let mut web = paths.iter().filter_map(|p| p.to_str());
        if let Some(u) = web.rfind(|u| address::is_web(u)) {
            let u = u.to_string();
            if self.doc.url.is_empty() || self.tabs.full() {
                self.open(&u, cx);
            } else {
                self.new_tab(false, Some(&u), cx);
            }
        }
    }

    fn answer(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        if id == logins::KEEP {
            self.login_answered(matches!(answer, Answer::Yes(_)), cx);
            return self.show_ask(cx);
        }
        if id != FIND_TEXT {
            self.ask_answered(id, answer, cx);
            return self.offer_login(false, cx);
        }
        if let Answer::Yes(t) = answer
            && !t.is_empty()
        {
            self.find_text.clone_from(&t);
            self.show_bars(true);
            self.spot = None;
            self.send(Cmd::Find(t.clone()));
            self.finding = Some(t);
        }
        self.show_ask(cx);
    }

    fn picked(&mut self, pick: Pick, paths: Option<Vec<PathBuf>>, cx: &mut Cx) {
        self.files_picked(pick, paths, cx);
    }

    fn job(&mut self, job: Job, event: JobEvent, cx: &mut Cx) {
        self.copied(job, event, cx);
    }

    fn low_memory(&mut self, level: u8, cx: &mut Cx) {
        if !cx.in_front() {
            if level >= 100 {
                self.sleep(cx);
            }
            return;
        }
        // In front the page is what the user came for. A heavy one stalls
        // the device as it loads: it goes only when nothing else is left.
        let out = (self.spare)().is_some_and(|mb| mb < SPARE_MB);
        if level == u8::MAX && out && self.sleep(cx) {
            self.doc.crashed = Some(true);
            cx.redraw();
        }
    }

    fn stop(&mut self, cx: &mut Cx) {
        self.sleep(cx);
        self.clear_uploads(cx);
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if self.asks.listing() {
            // Its list was left without a pick.
            self.chosen(None);
        }
        match self.view {
            View::Go => return self.go_key(key, cx),
            View::Tabs => return self.tabs_key(key, cx),
            View::Web => {}
        }
        if self.keys {
            return self.page_key(key);
        }
        if self.typing.is_some() {
            return self.typing_key(key, cx);
        }
        if self.doc.full {
            let by = match key {
                Key::Left => -SEEK,
                Key::Right => SEEK,
                _ => return,
            };
            self.send(Cmd::Media(Media::Seek(by)));
            return;
        }
        if let Some(d) = dir(key)
            && self.shows()
        {
            self.arrow(d, cx);
        }
    }

    fn key_up(&mut self, key: Key, cx: &mut Cx) {
        let Some(d) = dir(key) else {
            return;
        };
        self.cursor.release(d);
        if !self.cursor.any()
            && let Some(t) = self.glide.take()
        {
            cx.cancel(t);
        }
    }

    fn timer(&mut self, timer: Timer, cx: &mut Cx) {
        if self.mark == Some(timer) {
            self.mark = None;
            return;
        }
        if self.glide != Some(timer) {
            return;
        }
        if !self.cursor.gliding() {
            self.cursor.glide();
            self.spot = None;
            self.glide = Some(cx.every(cursor::FRAME_MS));
            self.ticked = gh0st_app::rt::now_ms();
        }
        // A late timer still covers the time that passed.
        let now = gh0st_app::rt::now_ms();
        let dt = now.saturating_sub(self.ticked).max(cursor::FRAME_MS);
        self.ticked = now;
        self.cursor.within(self.clear(cx.theme()));
        let at = self.cursor.at();
        let (dx, dy) = self.cursor.step(dt);
        // A whole page has nothing at its sides.
        let dx = if self.overview { 0 } else { dx };
        self.move_page(dx, dy, Cmd::Glide(dx, dy));
        if let Some(way) = self.push {
            // The mouse stays where it is, and rests at the page's side.
            self.cursor.put(at.0, at.1);
            if !self.goes_on(way) {
                self.halt(cx);
            }
        }
    }

    fn back(&mut self, cx: &mut Cx) -> bool {
        self.halt(cx);
        if self.view == View::Go {
            if self.typed() {
                self.entry.set("");
                self.look_up();
            } else if !self.doc.url.is_empty() {
                self.show_page(cx);
            } else {
                return true;
            }
            return false;
        }
        if self.view == View::Tabs {
            self.show_page(cx);
            return false;
        }
        if self.keys {
            self.keys = false;
            cx.toast("Keys are yours again");
            return false;
        }
        if self.finding.is_some() {
            self.end_find();
            return false;
        }
        if self.doc.full {
            self.send(Cmd::Media(Media::Full));
            return false;
        }
        if self.typing.is_some() {
            self.typing_done(cx);
        } else if self.desktop && !self.overview {
            self.look(false, cx);
        } else if self.doc.back && self.helper.is_some() {
            self.spot = None;
            self.send(Cmd::Back);
        } else {
            self.go(cx);
        }
        false
    }

    fn covered(&mut self, cx: &mut Cx) {
        self.halt(cx);
    }

    fn front(&mut self, front: bool, cx: &mut Cx) {
        self.halt(cx);
        self.send(Cmd::Front(front));
        if front && self.view == View::Web && self.doc.asleep {
            self.show_page(cx);
        }
    }

    fn ready(&mut self, watch: Watch, cx: &mut Cx) {
        if self.ring_said(watch, cx) {
            return cx.redraw();
        }
        if self.watch != Some(watch) {
            return;
        }
        while let Some(h) = &self.helper {
            match h.recv() {
                Some(e) => self.event(e, cx),
                None => {
                    if h.closed() {
                        self.gone(cx);
                    }
                    break;
                }
            }
        }
    }

    fn exited(&mut self, pid: i32, code: Option<i32>, cx: &mut Cx) {
        if self.helper.as_ref().and_then(Helper::pid) == Some(pid) {
            eprintln!("gh0st-browser: the helper exited: {code:?}");
            self.gone(cx);
        }
    }

    /// The cursor stays under a finger's or a mouse's hand: only the page
    /// moves on its own.
    fn cursor(&self) -> Option<(i32, i32)> {
        let on = self.view == View::Web && self.shows() && !self.doc.full;
        let mine = self.typing.is_none() && !self.keys && !self.finger;
        (on && mine).then(|| self.cursor.at())
    }

    fn pointer(&mut self, e: &Pointer, cx: &mut Cx) -> bool {
        if e.kind == PointerKind::Cancel {
            self.pull = None;
            return false;
        }
        if self.view != View::Web || !self.shows() || self.keys || self.doc.full {
            return false;
        }
        if self.typing.is_some() {
            // A press on the page over an open field is done with it.
            let page = e.target.is_none() && e.y < Browser::room(cx.theme());
            if page && e.kind == PointerKind::Press && !self.typing_long() {
                self.typing_done(cx);
                return true;
            }
            return false;
        }
        let was = self.spot.is_some();
        if e.kind == PointerKind::Move && self.pull.is_none() {
            // Nothing is down: the cursor goes along, over the chips too.
            (self.mouse, self.finger) = (true, false);
            self.spot = None;
            self.forget_jumps();
            self.cursor.put(e.x, e.y);
            self.lean(cx);
            return self.overview || was;
        }
        if e.target.is_some() && self.pull.is_none() {
            return false;
        }
        if let PointerKind::Wheel(n) = e.kind {
            self.scroll(0, n * NUDGE);
            return true;
        }
        self.cursor.put(e.x, e.y);
        match e.kind {
            PointerKind::Press => {
                self.halt(cx);
                (self.mouse, self.finger) = (true, e.touch);
                self.spot = None;
                self.pull = Some(((e.x, e.y), false));
            }
            PointerKind::Move => {
                let Some(((x, y), pulled)) = self.pull else {
                    return false;
                };
                let (dx, dy) = (x - e.x, y - e.y);
                if pulled || dx.abs().max(dy.abs()) > DRAG_SLOP {
                    self.pull = Some(((e.x, e.y), true));
                    self.scroll(dx, dy);
                }
            }
            PointerKind::Release if self.pull.take().is_some_and(|p| !p.1) => self.click(cx),
            _ => {}
        }
        true
    }

    fn draw(&self, ui: &mut Ui) {
        match self.view {
            View::Go => return self.draw_go(ui),
            View::Tabs => return self.draw_tabs(ui),
            View::Web => {}
        }
        if let Some(t) = self.typing.as_ref().filter(|t| t.is_long()) {
            return ui.text_area(&t.long, &t.field.hint);
        }
        self.draw_web(ui);
    }
}
