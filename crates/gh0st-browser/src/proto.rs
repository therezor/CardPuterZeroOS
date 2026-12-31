//! What the app and `gh0st-webd` say to each other: one message per
//! packet, fields split by tabs. Text from a page or a person is escaped
//! (`%XX`), so tabs and new lines in it survive. A text too long for one
//! packet goes in parts, each but the last marked `1`.

use gh0st_app::sidecar::{path_field, path_of};
use std::path::Path;

/// The protocol version both sides send in `hello`.
pub const VERSION: &str = "2";

/// Bytes of text in one packet, before escaping triples some of them. A
/// host's packets are smaller than the device's.
const PART: usize = 600;

pub fn esc(s: &str) -> String {
    path_field(Path::new(s))
}

pub fn unesc(f: &str) -> String {
    path_of(f).to_string_lossy().into_owned()
}

/// A way on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    pub const ALL: [Dir; 4] = [Dir::Left, Dir::Right, Dir::Up, Dir::Down];

    pub fn word(self) -> &'static str {
        match self {
            Dir::Left => "left",
            Dir::Right => "right",
            Dir::Up => "up",
            Dir::Down => "down",
        }
    }

    pub fn from_word(s: &str) -> Option<Dir> {
        Dir::ALL.into_iter().find(|d| d.word() == s)
    }

    /// One step that way.
    pub fn unit(self) -> (i32, i32) {
        match self {
            Dir::Left => (-1, 0),
            Dir::Right => (1, 0),
            Dir::Up => (0, -1),
            Dir::Down => (0, 1),
        }
    }
}

/// What a site is given that others aren't: the app keeps a list of each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sites {
    /// Laid out as on a phone.
    Phone,
    /// Laid out as on a computer, where others are as on a phone.
    Wide,
    /// No pictures, web fonts or scripts.
    Lite,
    /// Its ads and trackers load.
    Ads,
}

impl Sites {
    pub const ALL: [Sites; 4] = [Sites::Phone, Sites::Wide, Sites::Lite, Sites::Ads];

    pub fn word(self) -> &'static str {
        match self {
            Sites::Phone => "phone",
            Sites::Wide => "wide",
            Sites::Lite => "lite",
            Sites::Ads => "open",
        }
    }
}

/// The colours Reader draws in: `#rrggbb` for the background, the text,
/// faint text and links.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub dark: bool,
    pub colours: [String; 4],
}

/// What the page's sound or video is to do: the one that plays, or the
/// one that shows the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    /// Plays, or stops for a while.
    Play,
    /// So many seconds on, or back.
    Seek(i32),
    /// Fills the screen, or no longer.
    Full,
    /// Says where its file is, in an [`Event::Clip`].
    File,
}

/// What the app asks for. Places are in screen pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// The screen's size, and the rows a page keeps above an open field.
    Hello {
        w: u16,
        h: u16,
        room: u16,
    },
    Open(String),
    Back,
    Forward,
    Reload,
    Stop,
    /// The pointer moved, for a page that shows more under it.
    Move(i32, i32),
    Click(i32, i32),
    Scroll(i32, i32),
    /// A held key's scroll. It waits for a page that is far behind.
    Glide(i32, i32),
    /// To the top of the page (false) or its end.
    End(bool),
    /// The next link, button or field that way from a place.
    Jump(Dir, i32, i32),
    /// The text's size in percent. The page lays out again.
    TextSize(u16),
    /// Close up, one to one, from the page's place at `from`, or the page's
    /// whole width. `Point` says where what is at (x, y) went.
    Look {
        close: bool,
        x: i32,
        y: i32,
        from: (i32, i32),
    },
    /// Sites are as on a phone, but for the ones listed as `Wide`.
    Phones(bool),
    /// Text is no wider than the screen.
    Wrap(bool),
    /// An open field's whole text, and how many times it has been sent.
    Set {
        id: u32,
        rev: u32,
        text: String,
    },
    /// Enter in the open field.
    Go(u32),
    /// The field after or before the open one.
    Next(u32),
    Prev(u32),
    /// Typing is over; the text stays.
    Done(u32),
    /// A key for the page itself, by its X keysym name.
    Key(String),
    /// Behind another app (false) nothing runs.
    Front(bool),
    /// The answer to an `Ask`: yes or no, a text, and a password.
    Answer {
        id: u32,
        yes: bool,
        text: String,
        secret: String,
    },
    /// The option taken from a `Choice`, or none.
    Pick {
        id: u32,
        item: Option<u32>,
    },
    /// The files for an `Upload`, or none.
    Files {
        id: u32,
        paths: Vec<String>,
    },
    /// Marks a text on the page; an empty one ends it.
    Find(String),
    /// The next match, or the one before.
    FindNext(bool),
    /// Where the link at a place goes.
    Link(i32, i32),
    /// Ends a download that runs.
    Cancel(u32),
    /// Keeps the page as tab `from`, and shows tab `to`: as it was left, or
    /// else at `url`; with no `url`, an empty one. A private tab shares
    /// nothing with the others.
    Tab {
        from: u32,
        to: u32,
        private: bool,
        url: String,
    },
    /// Keeps the page as a tab, and ends.
    Sleep(u32),
    /// A tab was closed.
    Shut(u32),
    /// All of one list of sites, for their next load.
    Sites(Sites, Vec<String>),
    /// The page's article alone, or the page again.
    Reader(Option<Look>),
    Media(Media),
    /// Saves what is at an address: `Ask`s where to.
    Save(String),
    Quit,
}

fn on(b: bool) -> String {
    (if b { "1" } else { "0" }).to_string()
}

/// `text` in packets' worth, never cut inside a character.
fn parts(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while rest.len() > PART {
        let mut n = PART;
        while !rest.is_char_boundary(n) {
            n -= 1;
        }
        let (a, b) = rest.split_at(n);
        out.push(a);
        rest = b;
    }
    out.push(rest);
    out
}

impl Cmd {
    /// The packets that say this: one, but for a long text.
    pub fn packets(&self) -> Vec<Vec<String>> {
        let s = |w: &str| w.to_string();
        let one = |v: Vec<String>| vec![v];
        match self {
            Cmd::Hello { w, h, room } => one(vec![
                s("hello"),
                s(VERSION),
                w.to_string(),
                h.to_string(),
                room.to_string(),
            ]),
            Cmd::Open(u) => one(vec![s("open"), esc(u)]),
            Cmd::Back => one(vec![s("back")]),
            Cmd::Forward => one(vec![s("forward")]),
            Cmd::Reload => one(vec![s("reload")]),
            Cmd::Stop => one(vec![s("stop")]),
            Cmd::Move(x, y) => one(vec![s("move"), x.to_string(), y.to_string()]),
            Cmd::Click(x, y) => one(vec![s("click"), x.to_string(), y.to_string()]),
            Cmd::Scroll(x, y) => one(vec![s("scroll"), x.to_string(), y.to_string()]),
            Cmd::Glide(x, y) => one(vec![s("glide"), x.to_string(), y.to_string()]),
            Cmd::End(end) => one(vec![s("end"), on(*end)]),
            Cmd::Jump(d, x, y) => one(vec![s("jump"), s(d.word()), x.to_string(), y.to_string()]),
            Cmd::TextSize(p) => one(vec![s("textsize"), p.to_string()]),
            Cmd::Look { close, x, y, from } => one(vec![
                s("look"),
                s(if *close { "in" } else { "all" }),
                x.to_string(),
                y.to_string(),
                from.0.to_string(),
                from.1.to_string(),
            ]),
            Cmd::Phones(p) => one(vec![s("phones"), on(*p)]),
            Cmd::Wrap(w) => one(vec![s("wrap"), on(*w)]),
            Cmd::Set { id, rev, text } => {
                let p = parts(text);
                let last = p.len() - 1;
                p.iter()
                    .enumerate()
                    .map(|(i, t)| {
                        vec![
                            s("set"),
                            id.to_string(),
                            rev.to_string(),
                            on(i < last),
                            esc(t),
                        ]
                    })
                    .collect()
            }
            Cmd::Go(id) => one(vec![s("go"), id.to_string()]),
            Cmd::Next(id) => one(vec![s("next"), id.to_string()]),
            Cmd::Prev(id) => one(vec![s("prev"), id.to_string()]),
            Cmd::Done(id) => one(vec![s("done"), id.to_string()]),
            Cmd::Key(k) => one(vec![s("key"), esc(k)]),
            Cmd::Front(f) => one(vec![s("front"), on(*f)]),
            Cmd::Answer {
                id,
                yes,
                text,
                secret,
            } => one(vec![
                s("answer"),
                id.to_string(),
                on(*yes),
                esc(text),
                esc(secret),
            ]),
            Cmd::Pick { id, item } => one(vec![
                s("pick"),
                id.to_string(),
                item.map_or(s("none"), |i| i.to_string()),
            ]),
            Cmd::Files { id, paths } => {
                let mut v = vec![s("files"), id.to_string()];
                v.extend(paths.iter().map(|p| esc(p)));
                one(v)
            }
            Cmd::Find(t) => one(vec![s("find"), esc(t)]),
            Cmd::FindNext(on_) => one(vec![s("findnext"), on(*on_)]),
            Cmd::Link(x, y) => one(vec![s("link"), x.to_string(), y.to_string()]),
            Cmd::Cancel(id) => one(vec![s("cancel"), id.to_string()]),
            Cmd::Tab {
                from,
                to,
                private,
                url,
            } => one(vec![
                s("tab"),
                from.to_string(),
                to.to_string(),
                on(*private),
                esc(url),
            ]),
            Cmd::Sleep(id) => one(vec![s("sleep"), id.to_string()]),
            Cmd::Shut(id) => one(vec![s("shut"), id.to_string()]),
            Cmd::Sites(l, h) => {
                let mut v = vec![s("sites"), s(l.word())];
                v.extend(h.iter().map(|h| esc(h)));
                one(v)
            }
            Cmd::Media(m) => one(match m {
                Media::Play => vec![s("media"), s("play")],
                Media::Seek(n) => vec![s("media"), s("seek"), n.to_string()],
                Media::Full => vec![s("media"), s("full")],
                Media::File => vec![s("media"), s("file")],
            }),
            Cmd::Save(u) => one(vec![s("save"), esc(u)]),
            Cmd::Reader(None) => one(vec![s("reader"), on(false)]),
            Cmd::Reader(Some(l)) => {
                let mut v = vec![s("reader"), on(true), on(l.dark)];
                v.extend(l.colours.iter().cloned());
                one(v)
            }
            Cmd::Quit => one(vec![s("quit")]),
        }
    }

    /// One packet read back, and whether more of its text follows: the
    /// helper's side. None for a word it doesn't know, or a broken one.
    pub fn parse(f: &[String]) -> Option<(Cmd, bool)> {
        let int = |i: usize| f.get(i).and_then(|s| s.parse::<i32>().ok());
        let num = |i: usize| f.get(i).and_then(|s| s.parse::<u16>().ok());
        let id = |i: usize| f.get(i).and_then(|s| s.parse::<u32>().ok());
        let yes = |i: usize| f.get(i).is_some_and(|s| s == "1");
        let c = match f.first()?.as_str() {
            "hello" => Cmd::Hello {
                w: num(2)?,
                h: num(3)?,
                room: num(4)?,
            },
            "open" => Cmd::Open(unesc(f.get(1)?)),
            "back" => Cmd::Back,
            "forward" => Cmd::Forward,
            "reload" => Cmd::Reload,
            "stop" => Cmd::Stop,
            "move" => Cmd::Move(int(1)?, int(2)?),
            "click" => Cmd::Click(int(1)?, int(2)?),
            "scroll" => Cmd::Scroll(int(1)?, int(2)?),
            "glide" => Cmd::Glide(int(1)?, int(2)?),
            "end" => Cmd::End(yes(1)),
            "jump" => Cmd::Jump(Dir::from_word(f.get(1)?)?, int(2)?, int(3)?),
            "textsize" => Cmd::TextSize(num(1)?),
            "look" => Cmd::Look {
                close: f.get(1)? == "in",
                x: int(2)?,
                y: int(3)?,
                from: (int(4)?, int(5)?),
            },
            "phones" => Cmd::Phones(yes(1)),
            "wrap" => Cmd::Wrap(yes(1)),
            "set" => Cmd::Set {
                id: id(1)?,
                rev: id(2)?,
                text: unesc(f.get(4)?),
            },
            "go" => Cmd::Go(id(1)?),
            "next" => Cmd::Next(id(1)?),
            "prev" => Cmd::Prev(id(1)?),
            "done" => Cmd::Done(id(1)?),
            "key" => Cmd::Key(unesc(f.get(1)?)),
            "front" => Cmd::Front(yes(1)),
            "answer" => Cmd::Answer {
                id: id(1)?,
                yes: yes(2),
                text: unesc(f.get(3)?),
                secret: unesc(f.get(4)?),
            },
            "pick" => Cmd::Pick {
                id: id(1)?,
                item: id(2),
            },
            "files" => Cmd::Files {
                id: id(1)?,
                paths: f[2..].iter().map(|p| unesc(p)).collect(),
            },
            "find" => Cmd::Find(unesc(f.get(1)?)),
            "findnext" => Cmd::FindNext(yes(1)),
            "link" => Cmd::Link(int(1)?, int(2)?),
            "cancel" => Cmd::Cancel(id(1)?),
            "tab" => Cmd::Tab {
                from: id(1)?,
                to: id(2)?,
                private: yes(3),
                url: unesc(f.get(4)?),
            },
            "sleep" => Cmd::Sleep(id(1)?),
            "shut" => Cmd::Shut(id(1)?),
            "sites" => Cmd::Sites(
                Sites::ALL
                    .into_iter()
                    .find(|l| Some(l.word()) == f.get(1).map(String::as_str))?,
                f[2..].iter().map(|h| unesc(h)).collect(),
            ),
            "media" => Cmd::Media(match f.get(1)?.as_str() {
                "play" => Media::Play,
                "seek" => Media::Seek(int(2)?),
                "full" => Media::Full,
                _ => Media::File,
            }),
            "save" => Cmd::Save(unesc(f.get(1)?)),
            "reader" => Cmd::Reader(match yes(1) {
                true => Some(Look {
                    dark: yes(2),
                    colours: [f.get(3)?, f.get(4)?, f.get(5)?, f.get(6)?].map(|c| c.clone()),
                }),
                false => None,
            }),
            "quit" => Cmd::Quit,
            _ => return None,
        };
        let more = matches!(c, Cmd::Set { .. }) && yes(3);
        Some((c, more))
    }
}

/// What a link or a field under the cursor is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Spot {
    #[default]
    Link,
    Button,
    Field,
}

/// A rectangle on the screen, as the page says it: it may reach past it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FieldKind {
    #[default]
    Text,
    Password,
    /// Many lines: Enter is a new one.
    Long,
    Number,
    Email,
    Url,
    Phone,
    Search,
    Date,
    Time,
    Month,
    Week,
    DateTime,
}

impl FieldKind {
    pub fn word(self) -> &'static str {
        match self {
            FieldKind::Text => "text",
            FieldKind::Password => "password",
            FieldKind::Long => "long",
            FieldKind::Number => "number",
            FieldKind::Email => "email",
            FieldKind::Url => "url",
            FieldKind::Phone => "tel",
            FieldKind::Search => "search",
            FieldKind::Date => "date",
            FieldKind::Time => "time",
            FieldKind::Month => "month",
            FieldKind::Week => "week",
            FieldKind::DateTime => "datetime",
        }
    }

    /// How a date or a time is written, as the page reads it.
    pub fn pattern(self) -> Option<&'static str> {
        Some(match self {
            FieldKind::Date => "2027-12-31",
            FieldKind::Time => "18:30",
            FieldKind::Month => "2027-12",
            FieldKind::Week => "2027-W52",
            FieldKind::DateTime => "2027-12-31T18:30",
            _ => return None,
        })
    }

    pub fn from_word(s: &str) -> FieldKind {
        match s {
            "password" => FieldKind::Password,
            "long" => FieldKind::Long,
            "number" => FieldKind::Number,
            "email" => FieldKind::Email,
            "url" => FieldKind::Url,
            "tel" => FieldKind::Phone,
            "search" => FieldKind::Search,
            "date" => FieldKind::Date,
            "time" => FieldKind::Time,
            "month" => FieldKind::Month,
            "week" => FieldKind::Week,
            "datetime" => FieldKind::DateTime,
            _ => FieldKind::Text,
        }
    }
}

/// A field the user opened on the page. Its text follows in `Value`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Field {
    pub id: u32,
    pub kind: FieldKind,
    /// The page's own name for it, or empty.
    pub label: String,
    pub hint: String,
    /// The most characters it takes, 0 for no limit.
    pub max: u32,
    /// Another field follows, for Tab.
    pub more: bool,
    pub at: Place,
    /// It is part of a sign-in form: the name typed in that so far.
    pub login: Option<String>,
}

/// What a page wants answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskKind {
    /// A message: nothing to choose.
    Alert,
    Confirm,
    /// A line of text.
    Prompt,
    /// It would lose what was typed.
    Leave,
    /// A site's own name and password. The text is what it calls itself,
    /// the value `https` when no one in between hears the answer.
    Login,
    /// The same, after a wrong one.
    LoginAgain,
    /// A file to save. The text is its name, the value its size.
    Save,
}

impl AskKind {
    const ALL: [(AskKind, &'static str); 7] = [
        (AskKind::Alert, "alert"),
        (AskKind::Confirm, "confirm"),
        (AskKind::Prompt, "prompt"),
        (AskKind::Leave, "leave"),
        (AskKind::Login, "login"),
        (AskKind::LoginAgain, "again"),
        (AskKind::Save, "save"),
    ];

    pub fn word(self) -> &'static str {
        let found = AskKind::ALL.iter().find(|(k, _)| *k == self);
        found.map_or("alert", |(_, w)| w)
    }

    pub fn from_word(s: &str) -> Option<AskKind> {
        AskKind::ALL.iter().find(|(_, w)| *w == s).map(|(k, _)| *k)
    }
}

/// How a download goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Got {
    /// So many percent.
    Part(u8),
    Done,
    Failed,
}

/// Why a page didn't load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// No network at all.
    Offline,
    NotFound,
    Refused,
    /// The certificate isn't good.
    Unsafe,
    Timeout,
    Other,
}

impl Fail {
    pub fn word(self) -> &'static str {
        match self {
            Fail::Offline => "offline",
            Fail::NotFound => "notfound",
            Fail::Refused => "refused",
            Fail::Unsafe => "unsafe",
            Fail::Timeout => "timeout",
            Fail::Other => "other",
        }
    }

    fn from_word(s: &str) -> Fail {
        match s {
            "offline" => Fail::Offline,
            "notfound" => Fail::NotFound,
            "refused" => Fail::Refused,
            "unsafe" => Fail::Unsafe,
            "timeout" => Fail::Timeout,
            _ => Fail::Other,
        }
    }

    /// What the screen says.
    pub fn says(self) -> &'static str {
        match self {
            Fail::Offline => "No network",
            Fail::NotFound => "No such site",
            Fail::Refused => "The site isn't answering",
            Fail::Unsafe => "This site isn't safe",
            Fail::Timeout => "The site took too long",
            Fail::Other => "The page didn't load",
        }
    }

    /// What may be wrong, or what to do.
    pub fn note(self) -> &'static str {
        match self {
            Fail::Offline => "Join Wi-Fi in Settings.",
            Fail::NotFound => "Check the address for a typo.",
            Fail::Refused | Fail::Timeout => "It may be down, or busy.",
            Fail::Unsafe => "Its certificate is wrong. Someone may be in between.",
            Fail::Other => "",
        }
    }
}

/// What the helper tells the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Hello {
        version: String,
        engine: String,
    },
    Frame {
        slot: u32,
        seq: u32,
    },
    Url(String),
    Title(String),
    /// Loading, in percent; None once it is done.
    Load(Option<u8>),
    /// Back and Forward have somewhere to go.
    Nav {
        back: bool,
        forward: bool,
    },
    Fail(Fail, String),
    /// The page's place: rows above the screen and columns left of it, the
    /// most there can be of each, in screen pixels at this zoom, and
    /// whether that is close up.
    At {
        y: i32,
        max: i32,
        x: i32,
        max_x: i32,
        close: bool,
    },
    /// After `Look`: the pointer is here now, on what it was on.
    Point(i32, i32),
    /// The answer to `Jump`: what is there, or nothing that way.
    Spot(Option<(Spot, Place)>),
    Field(Field),
    /// A field's text as the page has it, after the app's `rev`th. `more`
    /// parts follow.
    Value {
        id: u32,
        rev: u32,
        more: bool,
        text: String,
    },
    /// The page took the field away.
    Gone(u32),
    /// https, with a good certificate.
    Secure(bool),
    /// The page's process died: memory, or a fault of its own.
    Crashed {
        memory: bool,
    },
    /// The page waits for a `Cmd::Answer`.
    Ask {
        id: u32,
        kind: AskKind,
        /// Who asks.
        host: String,
        text: String,
        value: String,
    },
    /// A list to pick one from, for a `Cmd::Pick`. Its `n` options follow.
    Choice {
        id: u32,
        n: u32,
    },
    Item {
        id: u32,
        n: u32,
        /// It is the one set now.
        now: bool,
        text: String,
    },
    /// The page took its list away.
    Unpick(u32),
    /// The page wants files, for a `Cmd::Files`: MIME types and `.ext`s.
    Upload {
        id: u32,
        many: bool,
        types: Vec<String>,
    },
    Download {
        id: u32,
        got: Got,
    },
    /// How many places a text was found in.
    Found(u32),
    /// The answer to `Cmd::Link`: an address, or empty.
    Link(String),
    /// A link the web has no page for: `mailto`, `tel`, another app's.
    Other(String),
    /// The page is laid out as on a computer, or for a phone: its site's
    /// choice.
    Desktop(bool),
    /// The page is its article alone, or all of it. None: it has no
    /// article.
    Reader(Option<bool>),
    /// The page has sound or video, and a video plays.
    Media {
        has: bool,
        plays: bool,
    },
    /// The page fills the screen, or no longer.
    Full(bool),
    /// The answer to [`Media::File`]: an address, or empty when the clip
    /// has no file of its own.
    Clip(String),
}

impl Event {
    /// The packet that says this: the fake helper's side.
    pub fn fields(&self) -> Vec<String> {
        let s = |w: &str| w.to_string();
        let place = |p: &Place| [p.x, p.y, p.w, p.h].map(|n| n.to_string());
        match self {
            Event::Hello { version, engine } => vec![s("hello"), s(version), esc(engine)],
            Event::Frame { slot, seq } => vec![s("frame"), slot.to_string(), seq.to_string()],
            Event::Url(u) => vec![s("url"), esc(u)],
            Event::Title(t) => vec![s("title"), esc(t)],
            Event::Load(Some(p)) => vec![s("load"), p.to_string()],
            Event::Load(None) => vec![s("load"), s("done")],
            Event::Nav { back, forward } => vec![s("nav"), on(*back), on(*forward)],
            Event::Fail(f, m) => vec![s("fail"), s(f.word()), esc(m)],
            Event::At {
                y,
                max,
                x,
                max_x,
                close,
            } => {
                let mut v = vec![s("at")];
                v.extend([y, max, x, max_x].map(|n| n.to_string()));
                v.push(on(*close));
                v
            }
            Event::Point(x, y) => vec![s("point"), x.to_string(), y.to_string()],
            Event::Spot(None) => vec![s("spot"), s("none")],
            Event::Spot(Some((k, p))) => {
                let k = match k {
                    Spot::Link => "link",
                    Spot::Button => "button",
                    Spot::Field => "field",
                };
                let mut v = vec![s("spot"), s(k)];
                v.extend(place(p));
                v
            }
            Event::Field(f) => {
                let mut v = vec![
                    s("field"),
                    f.id.to_string(),
                    s(f.kind.word()),
                    f.max.to_string(),
                    on(f.more),
                ];
                v.extend(place(&f.at));
                v.push(esc(&f.label));
                v.push(esc(&f.hint));
                v.push(on(f.login.is_some()));
                v.push(esc(f.login.as_deref().unwrap_or("")));
                v
            }
            Event::Value {
                id,
                rev,
                more,
                text,
            } => vec![
                s("value"),
                id.to_string(),
                rev.to_string(),
                on(*more),
                esc(text),
            ],
            Event::Gone(id) => vec![s("gone"), id.to_string()],
            Event::Secure(b) => vec![s("secure"), on(*b)],
            Event::Crashed { memory } => vec![s("crashed"), on(*memory)],
            Event::Ask {
                id,
                kind,
                host,
                text,
                value,
            } => vec![
                s("ask"),
                id.to_string(),
                s(kind.word()),
                esc(host),
                esc(text),
                esc(value),
            ],
            Event::Choice { id, n } => vec![s("choice"), id.to_string(), n.to_string()],
            Event::Item { id, n, now, text } => vec![
                s("item"),
                id.to_string(),
                n.to_string(),
                on(*now),
                esc(text),
            ],
            Event::Unpick(id) => vec![s("unpick"), id.to_string()],
            Event::Upload { id, many, types } => {
                let mut v = vec![s("upload"), id.to_string(), on(*many)];
                v.extend(types.iter().map(|t| esc(t)));
                v
            }
            Event::Download { id, got } => vec![
                s("download"),
                id.to_string(),
                match got {
                    Got::Part(p) => p.to_string(),
                    Got::Done => s("done"),
                    Got::Failed => s("failed"),
                },
            ],
            Event::Found(n) => vec![s("found"), n.to_string()],
            Event::Link(u) => vec![s("link"), esc(u)],
            Event::Other(w) => vec![s("other"), esc(w)],
            Event::Desktop(b) => vec![s("desktop"), on(*b)],
            Event::Reader(r) => vec![s("reader"), r.map_or(s("none"), on)],
            Event::Media { has, plays } => vec![s("media"), on(*has), on(*plays)],
            Event::Full(b) => vec![s("full"), on(*b)],
            Event::Clip(u) => vec![s("clip"), esc(u)],
        }
    }

    /// None for a word this version doesn't know, or a broken packet.
    pub fn parse(f: &[String]) -> Option<Event> {
        let text = |i: usize| f.get(i).map(|s| unesc(s));
        let int = |i: usize| f.get(i).and_then(|s| s.parse::<i32>().ok());
        let id = |i: usize| f.get(i).and_then(|s| s.parse::<u32>().ok());
        let yes = |i: usize| f.get(i).is_some_and(|s| s == "1");
        // A page's numbers can be anything: keep them where sums are safe.
        let near = |i: usize| int(i).map(|n| n.clamp(-100_000, 100_000));
        let place = |i: usize| {
            Some(Place {
                x: near(i)?,
                y: near(i + 1)?,
                w: near(i + 2)?.max(0),
                h: near(i + 3)?.max(0),
            })
        };
        Some(match f.first()?.as_str() {
            "hello" => Event::Hello {
                version: f.get(1)?.clone(),
                engine: text(2)?,
            },
            "frame" => Event::Frame {
                slot: id(1)?,
                seq: id(2)?,
            },
            "url" => Event::Url(text(1)?),
            "title" => Event::Title(text(1)?),
            "load" => Event::Load(match f.get(1)?.as_str() {
                "done" => None,
                p => Some(p.parse::<u8>().ok()?.min(100)),
            }),
            "nav" => Event::Nav {
                back: yes(1),
                forward: yes(2),
            },
            "fail" => Event::Fail(Fail::from_word(f.get(1)?), text(2).unwrap_or_default()),
            "at" => Event::At {
                y: int(1)?.max(0),
                max: int(2)?.max(0),
                x: int(3)?.max(0),
                max_x: int(4)?.max(0),
                close: yes(5),
            },
            "point" => Event::Point(int(1)?, int(2)?),
            "spot" => Event::Spot(match f.get(1)?.as_str() {
                "link" => Some((Spot::Link, place(2)?)),
                "button" => Some((Spot::Button, place(2)?)),
                "field" => Some((Spot::Field, place(2)?)),
                _ => None,
            }),
            "field" => Event::Field(Field {
                id: id(1)?,
                kind: FieldKind::from_word(f.get(2)?),
                max: id(3)?,
                more: yes(4),
                at: place(5)?,
                label: text(9).unwrap_or_default(),
                hint: text(10).unwrap_or_default(),
                login: text(12).filter(|_| yes(11)),
            }),
            "value" => Event::Value {
                id: id(1)?,
                rev: id(2)?,
                more: yes(3),
                text: text(4).unwrap_or_default(),
            },
            "gone" => Event::Gone(id(1)?),
            "secure" => Event::Secure(yes(1)),
            "crashed" => Event::Crashed { memory: yes(1) },
            "ask" => Event::Ask {
                id: id(1)?,
                kind: AskKind::from_word(f.get(2)?)?,
                host: text(3)?,
                text: text(4)?,
                value: text(5).unwrap_or_default(),
            },
            "choice" => Event::Choice {
                id: id(1)?,
                n: id(2)?,
            },
            "item" => Event::Item {
                id: id(1)?,
                n: id(2)?,
                now: yes(3),
                text: text(4)?,
            },
            "unpick" => Event::Unpick(id(1)?),
            "upload" => Event::Upload {
                id: id(1)?,
                many: yes(2),
                types: f.iter().skip(3).map(|t| unesc(t)).collect(),
            },
            "download" => Event::Download {
                id: id(1)?,
                got: match f.get(2)?.as_str() {
                    "done" => Got::Done,
                    "failed" => Got::Failed,
                    p => Got::Part(p.parse::<u8>().ok()?.min(100)),
                },
            },
            "found" => Event::Found(id(1)?),
            "link" => Event::Link(text(1)?),
            "other" => Event::Other(text(1)?),
            "desktop" => Event::Desktop(yes(1)),
            "media" => Event::Media {
                has: yes(1),
                plays: yes(2),
            },
            "full" => Event::Full(yes(1)),
            "clip" => Event::Clip(text(1)?),
            "reader" => Event::Reader((f.get(1)? != "none").then(|| yes(1))),
            _ => return None,
        })
    }

    /// The packets that carry a field's text: the fake helper's side.
    pub fn values(id: u32, rev: u32, text: &str) -> Vec<Event> {
        let p = parts(text);
        let last = p.len() - 1;
        p.iter()
            .enumerate()
            .map(|(i, t)| Event::Value {
                id,
                rev,
                more: i < last,
                text: t.to_string(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_event_reads_back() {
        let at = Place {
            x: 4,
            y: -20,
            w: 300,
            h: 22,
        };
        for e in [
            Event::Hello {
                version: "1".into(),
                engine: "WPE 2.54.6".into(),
            },
            Event::Frame { slot: 2, seq: 40 },
            Event::Url("https://a.b/c?d=%20\u{e9}".into()),
            Event::Title("Tab\there, 100%".into()),
            Event::Load(Some(40)),
            Event::Load(None),
            Event::Nav {
                back: true,
                forward: false,
            },
            Event::Fail(Fail::Unsafe, "expired".into()),
            Event::At {
                y: 10,
                max: 900,
                x: 4,
                max_x: 640,
                close: true,
            },
            Event::Point(-3, 80),
            Event::Spot(None),
            Event::Spot(Some((Spot::Field, at))),
            Event::Field(Field {
                id: 3,
                kind: FieldKind::Password,
                label: "Pass\nword".into(),
                hint: String::new(),
                max: 64,
                more: true,
                at,
                login: Some("me@x.org".into()),
            }),
            Event::Value {
                id: 3,
                rev: 2,
                more: false,
                text: "4 5".into(),
            },
            Event::Gone(3),
            Event::Secure(true),
            Event::Crashed { memory: true },
            Event::Ask {
                id: 1,
                kind: AskKind::LoginAgain,
                host: "a.b".into(),
                text: "Staff\tonly".into(),
                value: String::new(),
            },
            Event::Choice { id: 2, n: 1 },
            Event::Item {
                id: 2,
                n: 0,
                now: true,
                text: "One\n".into(),
            },
            Event::Unpick(2),
            Event::Upload {
                id: 3,
                many: true,
                types: vec!["image/*".into(), ".txt".into()],
            },
            Event::Download {
                id: 4,
                got: Got::Part(40),
            },
            Event::Download {
                id: 4,
                got: Got::Failed,
            },
            Event::Found(12),
            Event::Link(String::new()),
            Event::Other("mailto".into()),
            Event::Desktop(true),
            Event::Media {
                has: true,
                plays: false,
            },
            Event::Full(true),
            Event::Clip("https://a.org/v.mp4".into()),
            Event::Reader(None),
            Event::Reader(Some(true)),
            Event::Reader(Some(false)),
        ] {
            assert_eq!(Event::parse(&e.fields()), Some(e));
        }
    }

    #[test]
    fn every_command_reads_back() {
        for c in [
            Cmd::Hello {
                w: 320,
                h: 170,
                room: 90,
            },
            Cmd::Open("https://a.b/%20c".into()),
            Cmd::Back,
            Cmd::Forward,
            Cmd::Reload,
            Cmd::Stop,
            Cmd::Move(3, 4),
            Cmd::Click(3, 4),
            Cmd::Scroll(0, -40),
            Cmd::Glide(3, 12),
            Cmd::End(true),
            Cmd::Jump(Dir::Left, 10, 20),
            Cmd::TextSize(115),
            Cmd::Look {
                close: true,
                x: 9,
                y: 8,
                from: (0, 18),
            },
            Cmd::Look {
                close: false,
                x: 0,
                y: -1,
                from: (0, 0),
            },
            Cmd::Phones(true),
            Cmd::Wrap(false),
            Cmd::Set {
                id: 2,
                rev: 5,
                text: "a\tb".into(),
            },
            Cmd::Go(2),
            Cmd::Next(2),
            Cmd::Prev(2),
            Cmd::Done(2),
            Cmd::Key("Up".into()),
            Cmd::Front(false),
            Cmd::Answer {
                id: 1,
                yes: true,
                text: "me\t".into(),
                secret: "p%q".into(),
            },
            Cmd::Pick {
                id: 2,
                item: Some(4),
            },
            Cmd::Pick { id: 2, item: None },
            Cmd::Files {
                id: 3,
                paths: vec!["/a b".into(), "/c\nd".into()],
            },
            Cmd::Files {
                id: 3,
                paths: vec![],
            },
            Cmd::Find("two words".into()),
            Cmd::FindNext(true),
            Cmd::Link(4, 5),
            Cmd::Cancel(6),
            Cmd::Tab {
                from: 1,
                to: 2,
                private: true,
                url: "https://a.org/".into(),
            },
            Cmd::Sleep(2),
            Cmd::Shut(2),
            Cmd::Sites(Sites::Phone, vec!["a.org".into()]),
            Cmd::Media(Media::Play),
            Cmd::Media(Media::Seek(-10)),
            Cmd::Media(Media::Full),
            Cmd::Media(Media::File),
            Cmd::Save("https://a.org/v.mp4".into()),
            Cmd::Reader(Some(Look {
                dark: true,
                colours: ["#000000", "#ffffff", "#808080", "#40a0ff"].map(String::from),
            })),
            Cmd::Reader(None),
            Cmd::Sites(Sites::Ads, vec![]),
            Cmd::Quit,
        ] {
            let p = c.packets();
            assert_eq!(p.len(), 1);
            assert_eq!(Cmd::parse(&p[0]), Some((c, false)));
        }
        assert_eq!(Cmd::parse(&["jump".into(), "in".into()]), None);
    }

    #[test]
    fn a_broken_packet_is_nothing() {
        for p in [
            &["frame", "1"][..],
            &["frame", "x", "2"],
            &["load", "forty"],
            &["field", "1", "text"],
            &["spot", "link", "1", "2", "3"],
            &["news", "1"],
            &[],
        ] {
            let f: Vec<String> = p.iter().map(|s| s.to_string()).collect();
            assert_eq!(Event::parse(&f), None, "{p:?}");
        }
    }

    #[test]
    fn a_page_cant_send_numbers_that_overflow() {
        let f: Vec<String> = ["spot", "link", "2147483647", "-2147483648", "-5", "9"]
            .map(String::from)
            .to_vec();
        let Some(Event::Spot(Some((_, p)))) = Event::parse(&f) else {
            panic!("a spot");
        };
        assert_eq!((p.x, p.y, p.w), (100_000, -100_000, 0));
    }

    #[test]
    fn a_long_text_goes_in_parts_and_comes_back_whole() {
        let text = "caf\u{e9}\t\n%".repeat(400);
        let cmd = Cmd::Set {
            id: 7,
            rev: 1,
            text: text.clone(),
        };
        let p = cmd.packets();
        assert!(p.len() > 1);
        for f in &p {
            assert!(f.join("\t").len() <= gh0st_core::link::MAX);
        }
        let back: String = p.iter().map(|f| unesc(&f[4])).collect();
        assert_eq!(back, text);
        assert!(p[..p.len() - 1].iter().all(|f| f[3] == "1"));
        assert_eq!(p[p.len() - 1][3], "0");
    }
}
