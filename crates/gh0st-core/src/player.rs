//! The `player` line between the shell and `gh0st session`. The shell says
//! what a key means ([`Verb`]); the session says what plays ([`Playing`]).
//! Neither side knows how the other gets there: the shell has no bus, the
//! session no keys.

use crate::keys::code;

/// The link message's first field, both ways.
pub const LINE: &str = "player";

/// What a media key asks of the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Toggle,
    Next,
    Previous,
    Stop,
}

impl Verb {
    pub fn word(self) -> &'static str {
        match self {
            Verb::Toggle => "toggle",
            Verb::Next => "next",
            Verb::Previous => "previous",
            Verb::Stop => "stop",
        }
    }

    pub fn from_word(w: &str) -> Option<Verb> {
        [Verb::Toggle, Verb::Next, Verb::Previous, Verb::Stop]
            .into_iter()
            .find(|v| v.word() == w)
    }

    /// The verb a media key sends, if it is one.
    pub fn of_key(c: u16) -> Option<Verb> {
        match c {
            code::PLAYPAUSE => Some(Verb::Toggle),
            code::NEXTSONG => Some(Verb::Next),
            code::PREVIOUSSONG => Some(Verb::Previous),
            code::STOPCD => Some(Verb::Stop),
            _ => None,
        }
    }
}

/// What plays now, as the session tells the shell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Playing {
    /// Playing, not paused.
    pub on: bool,
    /// Either may be empty.
    pub title: String,
    pub artist: String,
}

impl Playing {
    /// The fields after [`LINE`]. None plays: no fields.
    pub fn fields(p: Option<&Playing>) -> Vec<&str> {
        match p {
            None => Vec::new(),
            Some(p) => vec![if p.on { "playing" } else { "paused" }, &p.title, &p.artist],
        }
    }

    /// Read back from the fields after [`LINE`]. None: nothing plays, or a
    /// line this side doesn't read.
    pub fn parse(f: &[String]) -> Option<Playing> {
        let on = match f.first().map(String::as_str) {
            Some("playing") => true,
            Some("paused") => false,
            _ => return None,
        };
        Some(Playing {
            on,
            title: f.get(1).cloned().unwrap_or_default(),
            artist: f.get(2).cloned().unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbs_read_back_and_come_from_the_media_keys() {
        for v in [Verb::Toggle, Verb::Next, Verb::Previous, Verb::Stop] {
            assert_eq!(Verb::from_word(v.word()), Some(v));
        }
        assert_eq!(Verb::from_word("PlayPause"), None);
        assert_eq!(Verb::of_key(code::PLAYPAUSE), Some(Verb::Toggle));
        assert_eq!(Verb::of_key(code::NEXTSONG), Some(Verb::Next));
        assert_eq!(Verb::of_key(code::PREVIOUSSONG), Some(Verb::Previous));
        assert_eq!(Verb::of_key(code::STOPCD), Some(Verb::Stop));
        assert_eq!(Verb::of_key(code::VOLUMEUP), None);
    }

    #[test]
    fn what_plays_reads_back() {
        let p = Playing {
            on: false,
            title: "Song".into(),
            artist: String::new(),
        };
        let f: Vec<String> = Playing::fields(Some(&p))
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(Playing::parse(&f), Some(p));
        assert!(Playing::fields(None).is_empty());
        assert_eq!(Playing::parse(&[]), None);
        assert_eq!(Playing::parse(&["stopped".into()]), None);
    }
}
