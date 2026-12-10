//! The media players on the session bus, through MPRIS: which one the shell
//! shows on the lock screen, and which one its media keys reach. The shell
//! hears only `player` lines (`gh0st_core::player`). [`Players`] keeps the
//! state with no I/O; [`PlayerBus`] asks the bus for it over the session's
//! connection, and run.rs routes what comes.

use gh0st_core::player::{Playing, Verb};
use gh0st_dbus::message::NO_REPLY;
use gh0st_dbus::{Conn, Kind, Message, Value, bus};

pub const PREFIX: &str = "org.mpris.MediaPlayer2.";
pub const PATH: &str = "/org/mpris/MediaPlayer2";
pub const IFACE: &str = "org.mpris.MediaPlayer2.Player";
/// Every player's state changes, and nothing else: no Seeked, no position.
pub const MATCH: &str = "type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='/org/mpris/MediaPlayer2',arg0='org.mpris.MediaPlayer2.Player'";
/// An app that makes names without end holds no more than this.
const MAX_PLAYERS: usize = 8;
/// A title is the app's word: this much is plenty for one elided line, and
/// keeps the link's message small.
const MAX_FIELD: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Playing,
    Paused,
    Stopped,
}

impl Status {
    fn of(v: &Value) -> Status {
        match v.inner().as_str() {
            Some("Playing") => Status::Playing,
            Some("Paused") => Status::Paused,
            _ => Status::Stopped,
        }
    }
}

struct Player {
    /// The `org.mpris.MediaPlayer2.*` name.
    name: String,
    /// Its unique name, which its signals come from.
    owner: String,
    status: Status,
    title: String,
    artist: String,
    /// When it came or last turned Playing or Paused: the newest shows.
    since: u64,
}

#[derive(Default)]
pub struct Players {
    list: Vec<Player>,
    /// Names asked for every property, not yet answered.
    asked: Vec<String>,
    /// Names to ask now: run.rs takes them.
    pub ask: Vec<String>,
    clock: u64,
}

impl Players {
    /// `ListNames` answered.
    pub fn names(&mut self, names: &[Value]) {
        for n in names.iter().filter_map(Value::as_str) {
            if n.starts_with(PREFIX) {
                self.want(n);
            }
        }
    }

    /// `NameOwnerChanged`: a player came, went, or passed to another
    /// process.
    pub fn owner_changed(&mut self, name: &str, new: &str) {
        if !name.starts_with(PREFIX) {
            return;
        }
        self.list.retain(|p| p.name != name);
        self.asked.retain(|n| n != name);
        if !new.is_empty() {
            self.want(name);
        }
    }

    fn want(&mut self, name: &str) {
        let known = self.list.len() + self.asked.len();
        if !self.asked.iter().any(|n| n == name) && known < MAX_PLAYERS {
            self.asked.push(name.to_string());
            self.ask.push(name.to_string());
        }
    }

    /// `GetAll` answered by `owner`, or failed (`props` None). A name that
    /// went since is dropped.
    pub fn all(&mut self, name: &str, owner: &str, props: Option<&Value>) {
        let Some(i) = self.asked.iter().position(|n| n == name) else {
            return;
        };
        self.asked.swap_remove(i);
        let Some(props) = props else {
            return;
        };
        self.list.retain(|p| p.name != name);
        self.clock += 1;
        let mut p = Player {
            name: name.to_string(),
            owner: owner.to_string(),
            status: Status::Stopped,
            title: String::new(),
            artist: String::new(),
            since: self.clock,
        };
        apply(&mut p, props);
        self.list.push(p);
    }

    /// `PropertiesChanged` from `sender`, its body as sent. Another
    /// sender's, or one for another interface, is ignored.
    pub fn changed(&mut self, sender: &str, body: &[Value]) {
        if body.first().and_then(Value::as_str) != Some(IFACE) {
            return;
        }
        let Some(i) = self.list.iter().position(|p| p.owner == sender) else {
            return;
        };
        let before = self.list[i].status;
        if let Some(props) = body.get(1) {
            apply(&mut self.list[i], props);
        }
        let p = &self.list[i];
        if p.status != before && p.status != Status::Stopped {
            self.clock += 1;
            self.list[i].since = self.clock;
        }
        // A player may name what changed without its value: ask again.
        let stale = body
            .get(2)
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
        if stale {
            let name = self.list[i].name.clone();
            self.list.remove(i);
            self.want(&name);
        }
    }

    /// The player that shows: the newest playing, else the newest paused.
    fn shown(&self) -> Option<&Player> {
        let newest = |s: Status| {
            self.list
                .iter()
                .filter(|p| p.status == s)
                .max_by_key(|p| p.since)
        };
        newest(Status::Playing).or_else(|| newest(Status::Paused))
    }

    /// What the shell is told.
    pub fn playing(&self) -> Option<Playing> {
        self.shown().map(|p| Playing {
            on: p.status == Status::Playing,
            title: p.title.clone(),
            artist: p.artist.clone(),
        })
    }

    /// The name a key goes to and the MPRIS method for `v`. The player
    /// that shows, else the newest stopped one, so play starts it again.
    pub fn call(&self, v: Verb) -> Option<(&str, &'static str)> {
        let member = match v {
            Verb::Toggle => "PlayPause",
            Verb::Next => "Next",
            Verb::Previous => "Previous",
            Verb::Stop => "Stop",
        };
        let p = self
            .shown()
            .or_else(|| self.list.iter().max_by_key(|p| p.since))?;
        Some((p.name.as_str(), member))
    }
}

/// What one of our calls asked.
enum Ask {
    Names,
    /// Every property of this player.
    All(String),
}

/// [`Players`] on the bus: the calls that fill it and the keys it takes.
#[derive(Default)]
pub struct PlayerBus {
    players: Players,
    pending: bus::Pending<Ask>,
    /// What the shell was last told plays.
    told: Option<Playing>,
}

impl PlayerBus {
    /// Asks for the players already there, as after a restart.
    pub fn start(&mut self, c: &mut Conn) {
        let m = Message::call(bus::NAME, bus::PATH, bus::NAME, "ListNames");
        self.call(c, m, Ask::Names);
    }

    fn call(&mut self, c: &mut Conn, m: Message, tag: Ask) {
        // A bus that failed ends the session's loop, which says why.
        let _ = self.pending.send(c, m, tag);
    }

    /// `NameOwnerChanged`, as the bus sent it.
    pub fn owner_changed(&mut self, name: &str, new: &str) {
        self.players.owner_changed(name, new);
    }

    /// A message for us, if it is one: a player's change, or an answer to
    /// our call. True when it was.
    pub fn take(&mut self, m: &Message) -> bool {
        match m.kind {
            Kind::Signal
                if m.is(bus::PROPERTIES, "PropertiesChanged")
                    && m.path.as_deref() == Some(PATH) =>
            {
                self.players
                    .changed(m.sender.as_deref().unwrap_or(""), &m.body);
                true
            }
            Kind::Return | Kind::Error => {
                let ok = m.kind == Kind::Return;
                match self.pending.take(m) {
                    Some(Ask::Names) => {
                        let names = m.body.first().and_then(Value::as_array);
                        self.players.names(names.filter(|_| ok).unwrap_or(&[]));
                        true
                    }
                    Some(Ask::All(name)) => {
                        let owner = m.sender.as_deref().unwrap_or("");
                        let props = m.body.first().filter(|_| ok);
                        self.players.all(&name, owner, props);
                        true
                    }
                    None => false,
                }
            }
            _ => false,
        }
    }

    /// Asks new players what they play. Returns what the shell must hear,
    /// when that changed: `Some(None)` is nothing plays.
    pub fn sync(&mut self, c: &mut Conn) -> Option<Option<Playing>> {
        for name in std::mem::take(&mut self.players.ask) {
            let m = Message::call(&name, PATH, bus::PROPERTIES, "GetAll").arg(Value::str(IFACE));
            self.call(c, m, Ask::All(name));
        }
        let now = self.players.playing();
        (now != self.told).then(|| {
            self.told = now.clone();
            now
        })
    }

    /// The shell's media key, to the player that shows. No player: nothing.
    pub fn verb(&mut self, c: &mut Conn, v: Verb) {
        if let Some((name, member)) = self.players.call(v) {
            let m = Message::call(name, PATH, IFACE, member).flags(NO_REPLY);
            let _ = c.send(m);
        }
    }
}

fn apply(p: &mut Player, props: &Value) {
    if let Some(s) = props.get("PlaybackStatus") {
        p.status = Status::of(s);
    }
    if let Some(md) = props.get("Metadata").map(Value::inner) {
        let field = |k| md.get(k).map(Value::inner);
        p.title = clean(field("xesam:title").and_then(Value::as_str));
        // A list by the spec; some players send one string.
        let artist = field("xesam:artist").and_then(|v| match v.as_array() {
            Some(a) => a.first().and_then(Value::as_str),
            None => v.as_str(),
        });
        p.artist = clean(artist);
    }
}

/// One line of the app's text: no control characters (a tab would split the
/// link's fields), trimmed and capped.
fn clean(s: Option<&str>) -> String {
    let s: String = s
        .unwrap_or("")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    s.trim().chars().take(MAX_FIELD).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "org.mpris.MediaPlayer2.a";
    const B: &str = "org.mpris.MediaPlayer2.b";

    fn props(status: &str, title: &str) -> Value {
        Value::props([
            ("PlaybackStatus", Value::str(status)),
            (
                "Metadata",
                Value::props([
                    ("xesam:title", Value::str(title)),
                    ("xesam:artist", Value::strs(["Artist"])),
                ]),
            ),
        ])
    }

    fn change(props: Value, invalid: &[&str]) -> Vec<Value> {
        vec![
            Value::str(IFACE),
            props,
            Value::strs(invalid.iter().copied()),
        ]
    }

    fn up(p: &mut Players, name: &str, owner: &str, status: &str, title: &str) {
        p.owner_changed(name, owner);
        p.ask.clear();
        p.all(name, owner, Some(&props(status, title)));
    }

    #[test]
    fn a_player_shows_from_its_first_answer() {
        let mut p = Players::default();
        p.names(&[Value::str("org.freedesktop.Notifications"), Value::str(A)]);
        assert_eq!(p.ask, [A]);
        p.all(A, ":1.4", Some(&props("Playing", "Song")));
        let got = p.playing().unwrap();
        assert!(got.on);
        assert_eq!(
            (got.title.as_str(), got.artist.as_str()),
            ("Song", "Artist")
        );
        assert_eq!(p.call(Verb::Toggle), Some((A, "PlayPause")));
    }

    #[test]
    fn the_newest_playing_shows_and_a_pause_hands_back() {
        let mut p = Players::default();
        up(&mut p, A, ":1.1", "Playing", "a");
        up(&mut p, B, ":1.2", "Playing", "b");
        assert_eq!(p.playing().unwrap().title, "b");
        p.changed(
            ":1.2",
            &change(
                Value::props([("PlaybackStatus", Value::str("Paused"))]),
                &[],
            ),
        );
        assert_eq!(p.playing().unwrap().title, "a", "the one still playing");
        p.changed(
            ":1.1",
            &change(
                Value::props([("PlaybackStatus", Value::str("Stopped"))]),
                &[],
            ),
        );
        let b = p.playing().unwrap();
        assert!(!b.on && b.title == "b", "else the newest paused");
        p.changed(
            ":1.2",
            &change(
                Value::props([("PlaybackStatus", Value::str("Stopped"))]),
                &[],
            ),
        );
        assert_eq!(p.playing(), None);
        // Nothing shows, but a key still reaches the newest: play starts
        // it again.
        assert_eq!(p.call(Verb::Toggle), Some((B, "PlayPause")));
    }

    #[test]
    fn a_player_that_goes_or_moves_is_dropped() {
        let mut p = Players::default();
        up(&mut p, A, ":1.1", "Playing", "a");
        p.owner_changed(A, "");
        assert_eq!(p.playing(), None);
        assert_eq!(p.call(Verb::Toggle), None);
        assert!(p.ask.is_empty());
        // Passed to another process: asked again, the old owner forgotten.
        up(&mut p, A, ":1.1", "Playing", "a");
        p.owner_changed(A, ":1.9");
        assert_eq!(p.ask, [A]);
        p.changed(":1.1", &change(props("Playing", "old"), &[]));
        assert_eq!(p.playing(), None, "not shown until it answers");
        p.all(A, ":1.9", Some(&props("Paused", "new")));
        assert_eq!(p.playing().unwrap().title, "new");
    }

    #[test]
    fn late_failed_and_strange_answers_change_nothing() {
        let mut p = Players::default();
        p.owner_changed(A, ":1.1");
        p.owner_changed(A, "");
        p.all(A, ":1.1", Some(&props("Playing", "late")));
        assert_eq!(p.playing(), None, "answered after it went");
        p.owner_changed(B, ":1.2");
        p.all(B, ":1.2", None);
        assert_eq!(p.playing(), None, "an error");
        up(&mut p, A, ":1.1", "Playing", "a");
        p.changed(":1.7", &change(props("Playing", "spoof"), &[]));
        p.changed(":1.1", &[Value::str("org.other"), props("Paused", "x")]);
        assert_eq!(p.playing().unwrap().title, "a");
        p.changed(
            ":1.1",
            &change(
                Value::props([("PlaybackStatus", Value::str("Buffering"))]),
                &[],
            ),
        );
        assert_eq!(p.playing(), None, "an unknown status is stopped");
    }

    #[test]
    fn named_without_a_value_is_asked_again() {
        let mut p = Players::default();
        up(&mut p, A, ":1.1", "Playing", "a");
        p.changed(":1.1", &change(Value::props::<&str>([]), &["Metadata"]));
        assert_eq!(p.ask, [A]);
        p.all(A, ":1.1", Some(&props("Playing", "b")));
        assert_eq!(p.playing().unwrap().title, "b");
    }

    #[test]
    fn titles_are_one_clean_short_line() {
        let mut p = Players::default();
        let md = Value::props([
            (
                "xesam:title",
                Value::str(format!("\tA\nB{}", "x".repeat(500))),
            ),
            ("xesam:artist", Value::str("One")),
        ]);
        let all = Value::props([
            ("PlaybackStatus", Value::str("Playing")),
            ("Metadata", Value::variant(md)),
        ]);
        p.owner_changed(A, ":1.1");
        p.all(A, ":1.1", Some(&all));
        let got = p.playing().unwrap();
        assert!(got.title.starts_with("A B"));
        assert_eq!(got.title.chars().count(), MAX_FIELD);
        assert_eq!(got.artist, "One", "a string, not a list");
    }

    /// What the fake bus got, after answering ListNames and GetAll as
    /// the bus and player `A` (owner `:1.4`) would.
    fn serve(pb: &mut PlayerBus, ours: &mut Conn, peer: &mut Conn, status: &str) -> Vec<Message> {
        let mut got = Vec::new();
        for _ in 0..20 {
            peer.fill().unwrap();
            while let Some(m) = peer.recv().unwrap() {
                let mut r = match m.member.as_deref() {
                    Some("ListNames") if !m.no_reply() => {
                        Message::reply(&m).arg(Value::strs(["org.freedesktop.DBus", ":1.4", A]))
                    }
                    Some("GetAll") => Message::reply(&m).arg(props(status, "Song")),
                    _ => {
                        got.push(m);
                        continue;
                    }
                };
                r.sender = Some(":1.4".into());
                peer.send(r).unwrap();
            }
            peer.flush().unwrap();
            ours.fill().unwrap();
            while let Some(m) = ours.recv().unwrap() {
                pb.take(&m);
            }
            ours.flush().unwrap();
        }
        got
    }

    #[test]
    fn the_bus_fills_it_and_a_key_reaches_the_player_that_shows() {
        let (a, b) = gh0st_dbus::conn::pair().unwrap();
        let mut ours = Conn::raw(a).unwrap();
        let mut peer = Conn::raw(b).unwrap();
        let mut pb = PlayerBus::default();
        pb.start(&mut ours);
        serve(&mut pb, &mut ours, &mut peer, "Playing");
        assert_eq!(pb.sync(&mut ours), None, "nothing yet: GetAll just went");
        serve(&mut pb, &mut ours, &mut peer, "Playing");
        let now = pb.sync(&mut ours).unwrap().unwrap();
        assert!(now.on && now.title == "Song");
        assert_eq!(pb.sync(&mut ours), None, "told once");

        pb.verb(&mut ours, Verb::Next);
        ours.flush().unwrap();
        let got = serve(&mut pb, &mut ours, &mut peer, "Playing");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].destination.as_deref(), Some(A));
        assert_eq!(got[0].member.as_deref(), Some("Next"));
        assert!(got[0].no_reply());

        let mut paused = Message::signal(PATH, bus::PROPERTIES, "PropertiesChanged")
            .arg(Value::str(IFACE))
            .arg(Value::props([("PlaybackStatus", Value::str("Paused"))]))
            .arg(Value::strs::<&str>([]));
        paused.sender = Some(":1.4".into());
        peer.send(paused).unwrap();
        serve(&mut pb, &mut ours, &mut peer, "Paused");
        assert!(!pb.sync(&mut ours).unwrap().unwrap().on);

        pb.owner_changed(A, "");
        assert_eq!(pb.sync(&mut ours), Some(None), "gone: nothing plays");
    }

    #[test]
    fn names_are_capped() {
        let mut p = Players::default();
        for i in 0..20 {
            p.owner_changed(&format!("{PREFIX}n{i}"), &format!(":1.{i}"));
        }
        assert_eq!(p.ask.len(), MAX_PLAYERS);
    }
}
