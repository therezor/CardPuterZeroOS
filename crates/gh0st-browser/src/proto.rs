//! What the app and `gh0st-webd` say to each other: one message per
//! packet, fields split by tabs. Text from a page or a person is escaped
//! (`%XX`), so tabs and new lines in it survive. A text too long for one
//! packet goes in parts, each but the last marked `1`.

use gh0st_app::sidecar::{path_field, path_of};
use std::path::Path;

/// The protocol version both sides send in `hello`.
pub const VERSION: &str = "1";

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
    /// To the top of the page (false) or its end.
    End(bool),
    /// The next link, button or field that way from a place.
    Jump(Dir, i32, i32),
    /// The text's size in percent. The page lays out again.
    TextSize(u16),
    /// Laid out as on a computer, or for a phone.
    Desktop(bool),
    /// The whole width of a desktop page, or one to one around a place.
    Look(Option<(i32, i32)>),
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
            Cmd::End(end) => one(vec![s("end"), on(*end)]),
            Cmd::Jump(d, x, y) => one(vec![s("jump"), s(d.word()), x.to_string(), y.to_string()]),
            Cmd::TextSize(p) => one(vec![s("textsize"), p.to_string()]),
            Cmd::Desktop(d) => one(vec![s("desktop"), on(*d)]),
            Cmd::Look(None) => one(vec![s("look"), s("all")]),
            Cmd::Look(Some((x, y))) => one(vec![s("look"), s("in"), x.to_string(), y.to_string()]),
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
            "end" => Cmd::End(yes(1)),
            "jump" => Cmd::Jump(Dir::from_word(f.get(1)?)?, int(2)?, int(3)?),
            "textsize" => Cmd::TextSize(num(1)?),
            "desktop" => Cmd::Desktop(yes(1)),
            "look" => Cmd::Look(match f.get(1)?.as_str() {
                "all" => None,
                _ => Some((int(2)?, int(3)?)),
            }),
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
        }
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
    /// The page's place: rows above the screen, and the most there can be.
    At {
        y: i32,
        max: i32,
    },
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
            Event::At { y, max } => vec![s("at"), y.to_string(), max.to_string()],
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
            },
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
            Event::At { y: 10, max: 900 },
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
            Cmd::End(true),
            Cmd::Jump(Dir::Left, 10, 20),
            Cmd::TextSize(115),
            Cmd::Desktop(true),
            Cmd::Look(None),
            Cmd::Look(Some((9, 8))),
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
