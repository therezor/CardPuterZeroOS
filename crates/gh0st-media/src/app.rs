//! Media: one page in five views.
//!
//! - **Start**: the places, Camera to Home.
//! - **Grid**: a folder as tiles, subfolders first.
//! - **Viewer**: a picture on the whole screen, fitted or filling it,
//!   zoomed to its own pixels, panned a third at a time.
//! - **Player**: a video or a moving picture on the whole screen.
//! - **Music**: a song with its cover, and the folder as its queue.
//!
//! The helper decodes everything; this page asks for exactly what the
//! screen shows, one ask at a time. docs/media.md has the keys.

use crate::files::{self, Entry, Look, Place, Sort};
use crate::helper::{Helper, Source};
use crate::mpris;
use crate::proto::{Cmd, Event, Fail, Flags, Info, Kind, PlayState, Tags};
use crate::resume::Resume;
use gh0st_app::media::{self, AskQueue, Picture, PictureView, SeekBar, Thumb, Viewer};
use gh0st_app::prelude::*;
use gh0st_app::watch::{Changes, DirWatch};
use gh0st_app::{Pick, PickSpec, Post};
use gh0st_ui::icon::{self, IconSize};
use gh0st_ui::theme::Metrics;
use gh0st_ui::{Rect, widgets};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub mod key {
    pub const SORT: &str = "gh0st.media.sort";
    pub const SHUFFLE: &str = "gh0st.media.shuffle";
    pub const REPEAT: &str = "gh0st.media.repeat";
    pub const HIDE: &str = "gh0st.media.hide-controls";
}

/// The notice music playing behind other apps leaves.
const NOW_PLAYING: &str = "playing";

const OPEN: u32 = 1;
const LEFT: u32 = 2;
const RIGHT: u32 = 3;
const UP: u32 = 4;
const DOWN: u32 = 5;
const SORT: u32 = 6;
const ZOOM_IN: u32 = 7;
const ZOOM_OUT: u32 = 8;
const FILL: u32 = 9;
const INFO: u32 = 10;
const PLAY: u32 = 11;
const BACK: u32 = 12;
const AHEAD: u32 = 13;
const SPEED: u32 = 14;
const AUDIO: u32 = 15;
const SUBS: u32 = 16;
const MARK_A: u32 = 17;
const MARK_B: u32 = 18;
const NO_REPEAT: u32 = 19;
const STEP: u32 = 20;
const PREV: u32 = 21;
const NEXT: u32 = 22;
const SHUFFLE: u32 = 23;
const REPEAT: u32 = 24;
const QUEUE: u32 = 25;
const SLIDES: u32 = 26;
const OPEN_FILE: u32 = 27;
const CHOOSE_FOLDER: u32 = 28;
/// A pointer press on the seek bar, as `Target::Raw`.
const SEEK: u32 = 29;
const HIDE: u32 = 30;

/// How far the arrows and 5 and 7 move a video.
const SEEK_MS: u64 = 10_000;
/// How long the controls stay over a playing video after the last key, in
/// seconds. 0: they never go.
const HIDES: [u64; 4] = [0, 3, 5, 10];
const HIDE_S: u64 = 3;
/// A slideshow's picture stays this long.
const SLIDE_MS: u64 = 4000;
/// The grid: columns, and rows on screen.
const SPEEDS: [u16; 6] = [50, 75, 100, 125, 150, 200];
/// The Sort row's values, in order.
const SORTS: [Sort; 2] = [Sort::Newest, Sort::Name];
/// Times the helper is started again with no answer between: one that
/// dies whatever it is asked would otherwise start for ever.
const RESTARTS: u32 = 3;
/// Tile pictures kept before those away from the screen go: a few
/// hundred kilobytes.
const FACES_KEPT: usize = 200;
/// A copy into the shown folder changes it once a file: it is read again
/// this long after the first change, not on each.
const RELIST_MS: u64 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Start,
    Grid,
    Viewer,
    Player,
    Music,
}

/// What an ask is for.
#[derive(Clone, Debug, PartialEq)]
enum For {
    /// A tile: the picture of `path` (a folder's face for a folder).
    Tile(PathBuf),
    Probe(PathBuf),
    Tags(PathBuf),
    /// The picture on screen, as asked.
    Full(PathBuf),
    /// A song's cover.
    Cover(PathBuf),
}

#[derive(Clone, Debug)]
struct Ask {
    id: u32,
    what: For,
    cmd: Cmd,
}

/// What the file chooser was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    File,
    Folder,
}

/// What plays.
#[derive(Clone, Debug)]
struct Playback {
    id: u32,
    path: PathBuf,
    bar: SeekBar,
    /// Where a drag on the bar is: the bar shows it, and the helper seeks
    /// there once, on the release.
    drag_ms: Option<u64>,
    state: PlayState,
    speed: usize,
    /// A set, waiting for B.
    mark: Option<u64>,
    audio: Option<u32>,
    subs: Option<u32>,
    slow: bool,
}

pub struct Media {
    source: Source,
    helper: Option<Helper>,
    watch: Option<Watch>,
    missing: bool,
    /// Deaths since the helper last answered.
    crashes: u32,
    places: Vec<Place>,
    /// How much each place holds, read as the start page opens.
    counts: Vec<String>,
    start: List,
    view: View,
    dir: PathBuf,
    dir_title: String,
    /// The folder the grid shows, watched: inotify, where there is one.
    folder: Option<(DirWatch, Watch, PathBuf)>,
    /// It changed since it was read.
    stale: bool,
    relist_at: Option<Timer>,
    /// Folders gone into, with the tile that was selected in each.
    trail: Vec<(PathBuf, usize)>,
    entries: Vec<Entry>,
    tiles: gh0st_app::Tiles,
    sort: Sort,
    context: String,
    /// Tile pictures by the file they show; an empty one could not be
    /// drawn.
    faces: HashMap<PathBuf, Picture>,
    /// A folder's face file, once looked for.
    folder_faces: HashMap<PathBuf, Option<PathBuf>>,
    infos: HashMap<PathBuf, Info>,
    fails: HashMap<PathBuf, Fail>,
    asks: AskQueue<Ask>,
    next_id: u32,
    full: Picture,
    pv: PictureView,
    /// The screen's metrics, from the theme once the page starts.
    m: Metrics,
    show_info: bool,
    /// Seconds the controls stay over a playing video, one of `HIDES`.
    hide_s: u64,
    /// The controls have had their time. `bare` says if they are gone.
    controls_out: bool,
    controls_at: Option<Timer>,
    slides: Option<Timer>,
    play: Option<Playback>,
    tags: Option<Tags>,
    cover: Picture,
    /// The songs to play, kept apart from the folder on screen: music plays
    /// on while the grid shows another. In the folder's order, and in
    /// play order with the one playing at qpos.
    plain: Vec<Entry>,
    queue: Vec<Entry>,
    qpos: usize,
    /// The id the next track will play under, once asked ahead.
    next_track: Option<(u32, usize)>,
    /// A next track given up on that the helper still holds: nothing takes
    /// back `play next`, so it plays it when this one ends.
    dropped_next: Option<u32>,
    shuffle: bool,
    repeat_all: bool,
    showing_queue: bool,
    queue_list: List,
    opened: Option<PathBuf>,
    /// A file opened here that its folder's listing hides: a dot file, or
    /// a name of no known type. It shows in that folder all the same.
    extra: Option<Entry>,
    quitting: bool,
    /// The file on screen is one another app opened here: Esc goes back
    /// to that app, not to this one's folder.
    given: bool,
    /// Where long clips stopped.
    resume: Resume,
    /// The app's own files, under the home it was given.
    data: PathBuf,
    /// What the file chooser was asked: a file to show, or a folder.
    asked: Option<(Pick, Asked)>,
    /// The music on the session bus, while it plays.
    mpris: Option<(mpris::Mpris, Watch)>,
    /// No bus, or another player has the name: not tried again until the
    /// music stops.
    mpris_failed: bool,
    /// The Now playing notice as posted: title, artist, playing. It is
    /// written again only when one of them changes.
    posted: Option<(String, String, bool)>,
    /// What plays is the music queue: it plays on behind the grid, behind
    /// pictures and behind other apps.
    music: bool,
}

impl Media {
    /// The app, opening `file` when one is given.
    pub fn new(file: Option<PathBuf>) -> Media {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/tmp".into()));
        Media::with(Source::from_env(), home, file)
    }

    /// The app over `source`, its places under `home`: for tests and
    /// mockups.
    pub fn with(source: Source, home: PathBuf, file: Option<PathBuf>) -> Media {
        let m = &gh0st_ui::Theme::default().m;
        Media {
            m: *m,
            source,
            helper: None,
            watch: None,
            missing: false,
            crashes: 0,
            places: files::places(&home),
            counts: Vec::new(),
            start: List::new(),
            view: View::Start,
            dir: PathBuf::new(),
            dir_title: String::new(),
            folder: None,
            stale: false,
            relist_at: None,
            trail: Vec::new(),
            entries: Vec::new(),
            tiles: gh0st_app::Tiles::fitting(m),
            sort: Sort::Newest,
            context: String::new(),
            faces: HashMap::new(),
            folder_faces: HashMap::new(),
            infos: HashMap::new(),
            fails: HashMap::new(),
            asks: AskQueue::new(),
            next_id: 1,
            full: Picture::default(),
            pv: PictureView::new(m.width, m.height),
            show_info: false,
            hide_s: HIDE_S,
            controls_out: false,
            controls_at: None,
            slides: None,
            play: None,
            tags: None,
            cover: Picture::default(),
            plain: Vec::new(),
            queue: Vec::new(),
            qpos: 0,
            next_track: None,
            dropped_next: None,
            shuffle: false,
            repeat_all: false,
            showing_queue: false,
            queue_list: List::stopping(),
            opened: file,
            extra: None,
            quitting: false,
            given: false,
            resume: Resume::none(),
            data: home.join(".local/share/gh0st-media"),
            asked: None,
            mpris: None,
            mpris_failed: false,
            posted: None,
            music: false,
        }
    }

    fn send(&self, cmd: &Cmd) {
        if let Some(h) = &self.helper {
            h.send(cmd);
        }
    }

    /// The helper keeps the viewed picture, up to 8 MP, for pans and
    /// zooms: it goes once nothing shows it.
    fn forget(&self) {
        if matches!(self.view, View::Viewer | View::Player) {
            self.send(&Cmd::Forget);
        }
    }

    fn id(&mut self) -> u32 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.next_id
    }

    fn launch(&mut self, cx: &mut Cx) {
        match Helper::start(&self.source, (self.m.width * self.m.height) as usize) {
            Ok(h) => {
                self.watch = Some(cx.watch(h.fd()));
                if let Some(pid) = h.pid() {
                    cx.adopt(pid);
                }
                h.send(&Cmd::Hello);
                self.helper = Some(h);
                self.missing = false;
            }
            Err(e) => {
                eprintln!("gh0st-media: helper: {e}");
                self.missing = true;
            }
        }
    }

    fn ask(&mut self, what: For) {
        let p = |p: &PathBuf| p.clone();
        match &what {
            For::Tile(path) => {
                let same = |a: &Ask| a.what == what;
                if self.faces.contains_key(path) || self.asks.has(same) {
                    return;
                }
            }
            For::Full(_) => self.asks.retain(|a| !matches!(a.what, For::Full(_))),
            For::Cover(_) => self.asks.retain(|a| !matches!(a.what, For::Cover(_))),
            For::Probe(path) | For::Tags(path) => {
                if self.infos.contains_key(path) && matches!(what, For::Probe(_)) {
                    return;
                }
            }
        }
        let id = self.id();
        let m = &{ self.m };
        let cmd = match &what {
            For::Tile(path) => Cmd::Thumb {
                id,
                w: m.thumb_w as u16,
                h: m.thumb_h as u16,
                path: p(path),
            },
            For::Probe(path) => Cmd::Probe { id, path: p(path) },
            For::Tags(path) => Cmd::Tags { id, path: p(path) },
            For::Full(path) => Cmd::View {
                id,
                w: m.width as u16,
                h: m.height as u16,
                zoom: self.pv.zoom(),
                cx: self.pv.centre().0,
                cy: self.pv.centre().1,
                path: p(path),
            },
            For::Cover(path) => {
                let s = cover_side(m) as u16;
                Cmd::View {
                    id,
                    w: s,
                    h: s,
                    zoom: 1.0,
                    cx: 0.5,
                    cy: 0.5,
                    path: p(path),
                }
            }
        };
        let urgent = matches!(what, For::Full(_) | For::Probe(_) | For::Cover(_));
        let a = Ask { id, what, cmd };
        if urgent {
            self.asks.push_front(a);
        } else {
            self.asks.push(a);
        }
        self.next_ask();
    }

    fn next_ask(&mut self) {
        if let Some(cmd) = self.asks.take_next().map(|a| a.cmd.clone()) {
            self.send(&cmd);
        }
    }

    // ---- folders

    fn open_dir(&mut self, dir: PathBuf, select: usize, cx: &mut Cx) {
        // Music plays on in any folder; a video or a moving picture stops.
        if !self.music {
            self.stop_play();
        }
        // A helper that kept dying gets another go with a new folder. Asks
        // made meanwhile went nowhere: the one taken would hold the rest.
        if self.helper.is_none() && self.crashes > RESTARTS {
            self.crashes = 0;
            self.asks.clear();
            self.launch(cx);
        }
        if let Some(t) = self.slides.take() {
            cx.cancel(t);
            cx.keep_awake(false);
        }
        self.dir = dir;
        self.dir_title = self.title_of_dir();
        self.watch_dir(cx);
        self.entries = self.listing();
        self.tiles = gh0st_app::Tiles::fitting(&self.m);
        self.tiles.set_len(self.entries.len());
        self.tiles.select(select);
        self.trim();
        self.forget();
        self.view = View::Grid;
        self.asks.retain(|a| !matches!(a.what, For::Tile(_)));
        self.want_tiles();
    }

    /// Lets go of what can be asked for again: tile pictures away from the
    /// screen, and what was learned of files in other folders. A tile that
    /// failed keeps its empty picture, so it is not asked for again.
    fn trim(&mut self) {
        let (first, n) = self.tiles.window();
        let cols = self.tiles.cols();
        let from = first.saturating_sub(cols);
        let to = (first + n + cols).min(self.entries.len());
        let near: HashSet<PathBuf> = self
            .entries
            .get(from..to)
            .unwrap_or(&[])
            .iter()
            .filter_map(|e| match e.look {
                Look::Folder => self.folder_faces.get(&e.path).cloned().flatten(),
                _ => Some(e.path.clone()),
            })
            .collect();
        self.faces
            .retain(|p, pic| pic.is_empty() || near.contains(p));
        let dir = self.dir.as_path();
        let playing = self.play.as_ref().map(|p| p.path.as_path());
        self.infos
            .retain(|p, _| p.parent() == Some(dir) || Some(p.as_path()) == playing);
        // Folders on the way back up keep theirs: finding one reads a folder.
        let trail = &self.trail;
        self.folder_faces.retain(|k, _| {
            k.parent()
                .is_some_and(|d| d == dir || trail.iter().any(|(t, _)| t == d))
        });
    }

    /// Watches the folder the grid shows, so a file added or removed shows.
    fn watch_dir(&mut self, cx: &mut Cx) {
        self.stale = false;
        if self.folder.as_ref().is_some_and(|(_, _, d)| *d == self.dir) {
            return;
        }
        if let Some((_, w, _)) = self.folder.take() {
            cx.unwatch(w);
        }
        if let Ok(dw) = DirWatch::new(&self.dir) {
            let w = cx.watch(dw.fd());
            self.folder = Some((dw, w, self.dir.clone()));
        }
    }

    /// The shown folder changed: what changed is asked for again, and the
    /// grid is read again soon if it shows.
    fn dir_changed(&mut self, c: Changes, cx: &mut Cx) {
        if c == Changes::default() {
            return;
        }
        for n in &c.names {
            let p = self.dir.join(n);
            self.faces.remove(&p);
            self.folder_faces.remove(&p);
            self.infos.remove(&p);
            self.fails.remove(&p);
        }
        self.stale = true;
        if self.relist_at.is_none() && self.view == View::Grid && cx.in_front() {
            self.relist_at = Some(cx.after(RELIST_MS));
        }
    }

    /// Reads the folder again, the selected file kept selected if it is
    /// still there.
    fn relist(&mut self) {
        self.stale = false;
        let at = self.entry().map(|e| e.path.clone());
        let old = self.tiles.at();
        self.entries = self.listing();
        self.tiles.set_len(self.entries.len());
        let i = at
            .and_then(|p| self.entries.iter().position(|e| e.path == p))
            .unwrap_or(old);
        self.tiles.select(i);
        self.asks.retain(|a| !matches!(a.what, For::Tile(_)));
        self.want_tiles();
    }

    /// Back to the grid from a file, read again if its folder changed.
    fn grid_again(&mut self) {
        self.view = View::Grid;
        if self.stale {
            self.relist();
        } else {
            self.want_tiles();
        }
    }

    /// Where clips stopped is history too: kept only while Settings lets
    /// apps remember, and read again each time, since its Clear may have
    /// taken it.
    fn read_positions(&mut self, cx: &Cx) {
        self.resume = if cx.remembers_recent() {
            Resume::load(self.data.join("positions"))
        } else {
            Resume::none()
        };
    }

    fn save_positions(&mut self, cx: &Cx) {
        if cx.remembers_recent() {
            self.resume.save();
        } else {
            self.resume = Resume::none();
        }
    }

    /// The folder's entries in the order the grid shows them.
    fn listing(&self) -> Vec<Entry> {
        let mut v = files::list(&self.dir, self.sort);
        // A folder of songs (an album, with its cover) plays in its own
        // order.
        let songs = v.iter().filter(|e| e.look == Look::Sound).count();
        let shows = v
            .iter()
            .filter(|e| matches!(e.look, Look::Picture | Look::Video))
            .count();
        if songs > shows && self.sort != Sort::Name {
            v = files::list(&self.dir, Sort::Name);
        }
        let hidden = self
            .extra
            .as_ref()
            .filter(|x| x.path.parent() == Some(self.dir.as_path()))
            .filter(|x| !v.iter().any(|e| e.path == x.path) && x.path.is_file());
        if let Some(x) = hidden {
            let at = v
                .iter()
                .position(|e| e.look != Look::Folder)
                .unwrap_or(v.len());
            v.insert(at, x.clone());
        }
        v
    }

    /// The start page, with how much each place holds now.
    fn show_start(&mut self) {
        self.view = View::Start;
        self.counts = self
            .places
            .iter()
            .map(|p| match std::fs::read_dir(&p.path) {
                Ok(rd) => rd.flatten().count().to_string(),
                Err(_) => String::new(),
            })
            .collect();
    }

    fn title_of_dir(&self) -> String {
        if let Some(p) = self.places.iter().find(|p| p.path == self.dir) {
            return p.name.to_string();
        }
        self.dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/".into())
    }

    /// The file a tile shows: the file itself, or a folder's face.
    fn face_of(&mut self, e: &Entry) -> Option<PathBuf> {
        if e.look != Look::Folder {
            return Some(e.path.clone());
        }
        self.folder_faces
            .entry(e.path.clone())
            .or_insert_with(|| files::folder_face(&e.path))
            .clone()
    }

    /// The tiles on screen and the row past it.
    fn want_tiles(&mut self) {
        if self.faces.len() > FACES_KEPT {
            self.trim();
        }
        let (first, n) = self.tiles.window();
        let end = (first + n + self.tiles.cols()).min(self.entries.len());
        for i in first..end {
            let e = self.entries[i].clone();
            if let Some(f) = self.face_of(&e) {
                self.ask(For::Tile(f));
            }
        }
        self.count_context();
    }

    /// The grid names the selected tile in the top bar; a whole-screen
    /// picture says where it is in the folder.
    fn count_context(&mut self) {
        self.context = match (self.view, self.entry()) {
            (View::Grid, Some(e)) => e.name.clone(),
            (_, Some(_)) => format!("{} of {}", self.tiles.at() + 1, self.entries.len()),
            _ => String::new(),
        };
    }

    // ---- one file

    fn entry(&self) -> Option<&Entry> {
        self.entries.get(self.tiles.at())
    }

    /// Opens the selected entry: a folder, a picture, a video or a song.
    fn open(&mut self, cx: &mut Cx) {
        let Some(e) = self.entry().cloned() else {
            return;
        };
        if e.look != Look::Folder {
            cx.recent(&e.path);
        }
        match e.look {
            Look::Folder => {
                self.trail.push((self.dir.clone(), self.tiles.at()));
                self.open_dir(e.path, 0, cx);
            }
            Look::Picture | Look::Video => self.show(cx),
            // The song playing: back to its page, not from the start.
            Look::Sound
                if self.music && self.queue.get(self.qpos).map(|q| &q.path) == Some(&e.path) =>
            {
                self.view = View::Music;
                cx.redraw();
            }
            Look::Sound => self.music(cx),
        }
    }

    /// The selected picture or video, on the whole screen.
    fn show(&mut self, cx: &mut Cx) {
        let Some(e) = self.entry().cloned() else {
            return;
        };
        // Music plays on under a picture; a video takes the player.
        if !(self.music && e.look == Look::Picture) {
            self.stop_play();
        }
        // A moving picture plays in the player as soon as it shows. Under
        // music it shows still: the helper has one player.
        let anim = self.is_anim(&e.path) && !self.music;
        let player = e.look == Look::Video || anim;
        if player {
            self.forget();
        }
        self.full = Picture::default();
        self.show_info = false;
        self.pv.set_fill(false);
        self.pv.show(self.infos.get(&e.path).map(|i| (i.w, i.h)));
        self.view = if player { View::Player } else { View::Viewer };
        self.count_context();
        self.ask(For::Probe(e.path.clone()));
        if anim {
            self.start_play(cx, e.path, Flags::default());
        } else if self.infos.contains_key(&e.path) {
            self.ask(For::Full(e.path));
        }
    }

    fn start_play(&mut self, cx: &mut Cx, path: PathBuf, flags: Flags) {
        // A track says it is music once started (`track`).
        self.music = false;
        let id = self.id();
        let m = &{ self.m };
        let audio = flags.audio;
        let subs = flags.subs;
        self.send(&Cmd::PlayOpen {
            id,
            w: m.width as u16,
            h: m.height as u16,
            flags,
            path: path.clone(),
        });
        self.play = Some(Playback {
            id,
            path,
            bar: SeekBar::default(),
            drag_ms: None,
            state: PlayState::Playing,
            speed: 2,
            mark: None,
            audio,
            subs,
            slow: false,
        });
        cx.keep_awake(self.seeking());
    }

    fn stop_play(&mut self) {
        if self.end_play().is_some() {
            self.send(&Cmd::Stop);
        }
    }

    /// Lets go of what plays, keeping where a long clip got to: the file.
    /// The helper is told to stop by the caller, or has stopped.
    fn end_play(&mut self) -> Option<PathBuf> {
        let p = self.play.take();
        if let Some(p) = p.as_ref().filter(|p| !self.music && p.bar.dur_ms > 0) {
            self.resume.set(&p.path, p.bar.pos_ms, p.bar.dur_ms);
        }
        self.next_track = None;
        self.dropped_next = None;
        self.music = false;
        p.map(|p| p.path)
    }

    fn play_pause(&mut self, cx: &mut Cx) {
        let Some(e) = self.current() else {
            return;
        };
        match self.play.as_ref().map(|p| p.state) {
            // The queue again, as music: ahead, MPRIS and the notice.
            None if self.view == View::Music => self.track(cx),
            None => {
                // A long clip goes on from where it stopped.
                let at = if self.view == View::Player {
                    self.resume.get(&e).unwrap_or(0)
                } else {
                    0
                };
                if at > 0 {
                    cx.toast(&format!("From {}", gh0st_app::media::clock(at)));
                }
                let flags = Flags {
                    at_ms: at,
                    ..Flags::default()
                };
                self.start_play(cx, e, flags)
            }
            Some(PlayState::Playing) => {
                self.send(&Cmd::Pause);
                if let Some(p) = &mut self.play {
                    p.state = PlayState::Paused;
                }
                cx.keep_awake(false);
            }
            Some(_) => {
                self.send(&Cmd::Resume);
                if let Some(p) = &mut self.play {
                    p.state = PlayState::Playing;
                }
                cx.keep_awake(self.seeking());
            }
        }
    }

    fn seek(&mut self, ahead: bool) {
        let Some(p) = &mut self.play else {
            return;
        };
        let b = &mut p.bar;
        let to = if ahead {
            b.pos_ms + SEEK_MS
        } else {
            b.pos_ms.saturating_sub(SEEK_MS)
        };
        b.pos_ms = if b.dur_ms > 0 { to.min(b.dur_ms) } else { to };
        let at = b.pos_ms;
        self.send(&Cmd::Seek(at));
    }

    /// Goes to `at`, where a drag on the bar was let go.
    fn seek_to(&mut self, at: u64) {
        let Some(p) = &mut self.play else {
            return;
        };
        p.bar.pos_ms = at.min(p.bar.dur_ms);
        let at = p.bar.pos_ms;
        self.send(&Cmd::Seek(at));
    }

    /// The bar as it shows: at the drag while there is one.
    fn shown_bar(p: &Playback) -> SeekBar {
        let mut bar = p.bar;
        if let Some(at) = p.drag_ms {
            bar.pos_ms = at;
        }
        bar
    }

    /// The file on screen or playing.
    fn current(&self) -> Option<PathBuf> {
        match self.view {
            View::Music => self.track_path(),
            _ => self.entry().map(|e| e.path.clone()),
        }
    }

    /// A moving picture, as its probe said.
    fn is_anim(&self, path: &Path) -> bool {
        self.infos.get(path).is_some_and(|i| i.kind == Kind::Anim)
    }

    /// A video plays in the player: the arrows move through it, not the
    /// folder, and it keeps the screen on. A moving picture does neither.
    fn seeking(&self) -> bool {
        self.view == View::Player && self.play.as_ref().is_some_and(|p| !self.is_anim(&p.path))
    }

    fn playing(&self) -> bool {
        self.play
            .as_ref()
            .is_some_and(|p| p.state == PlayState::Playing)
    }

    /// The video has the screen to itself. Paused, ended, dragged along
    /// its bar or under its details, it keeps the controls.
    fn bare(&self) -> bool {
        self.controls_out
            && self.seeking()
            && self.playing()
            && !self.show_info
            && self.play.as_ref().is_some_and(|p| p.drag_ms.is_none())
    }

    /// Shows the controls, and starts their time again while a video plays.
    fn show_controls(&mut self, cx: &mut Cx) {
        self.controls_out = false;
        if let Some(t) = self.controls_at.take() {
            cx.cancel(t);
        }
        self.time_controls(cx);
    }

    /// Starts the controls' time if a video plays and it has not begun: a
    /// video wound back from its end plays on with no key.
    fn time_controls(&mut self, cx: &mut Cx) {
        let begun = self.controls_out || self.controls_at.is_some();
        if self.hide_s > 0 && !begun && self.seeking() && self.playing() {
            self.controls_at = Some(cx.after(self.hide_s * 1000));
        }
    }

    /// The next or previous picture or video in the folder, folders and
    /// songs passed over.
    fn step(&mut self, by: isize, cx: &mut Cx) {
        let n = self.entries.len() as isize;
        let mut i = self.tiles.at() as isize;
        loop {
            i += by;
            if i < 0 || i >= n {
                return;
            }
            if matches!(self.entries[i as usize].look, Look::Picture | Look::Video) {
                break;
            }
        }
        self.tiles.select(i as usize);
        self.show(cx);
    }

    // ---- music

    /// Plays the selected song, the folder's songs as the queue.
    fn music(&mut self, cx: &mut Cx) {
        self.stop_play();
        let at = self.entry().map(|e| e.path.clone());
        self.plain = self
            .entries
            .iter()
            .filter(|e| e.look == Look::Sound)
            .cloned()
            .collect();
        self.order_queue(at);
        self.view = View::Music;
        self.track(cx);
    }

    /// The queue in the folder's order, or shuffled with `at` first; `at`
    /// is at qpos either way.
    fn order_queue(&mut self, at: Option<PathBuf>) {
        let first = at
            .as_ref()
            .and_then(|p| self.plain.iter().position(|e| &e.path == p))
            .unwrap_or(0);
        let mut q: Vec<usize> = (0..self.plain.len()).collect();
        if self.shuffle {
            shuffle_from(&mut q, first, gh0st_app::rt::now_ms());
        }
        self.queue = q.iter().map(|&i| self.plain[i].clone()).collect();
        self.qpos = q.iter().position(|&i| i == first).unwrap_or(0);
    }

    /// Starts the queue's track at qpos.
    fn track(&mut self, cx: &mut Cx) {
        let Some(path) = self.track_path() else {
            return;
        };
        self.tags = None;
        self.cover = Picture::default();
        self.ask(For::Tags(path.clone()));
        self.ask(For::Cover(path.clone()));
        self.start_play(cx, path, Flags::default());
        self.music = true;
        self.ahead();
        cx.keep_awake(false);
        self.sync_mpris(cx);
    }

    /// The queue's track, whatever is on screen.
    fn track_path(&self) -> Option<PathBuf> {
        self.queue.get(self.qpos).map(|e| e.path.clone())
    }

    /// What MPRIS clients are told.
    fn mpris_state(&self) -> mpris::State {
        let Some(p) = self.play.as_ref().filter(|_| self.music) else {
            return mpris::State::default();
        };
        let path = self.track_path().unwrap_or_default();
        let (title, artist, album) = match &self.tags {
            Some(t) => (t.title.as_str(), t.artist.clone(), t.album.clone()),
            None => ("", String::new(), String::new()),
        };
        mpris::State {
            status: match p.state {
                PlayState::Playing => mpris::Status::Playing,
                PlayState::Paused | PlayState::Done => mpris::Status::Paused,
            },
            title: mpris::title_of(title, &path),
            artist,
            album,
            length_ms: p.bar.dur_ms,
            pos_ms: p.bar.pos_ms,
            track: self.qpos as u32 + 1,
            can_next: self.qpos + 1 < self.queue.len() || self.repeat_all,
            can_prev: !self.queue.is_empty(),
            shuffle: self.shuffle,
            repeat: self.repeat_all,
        }
    }

    /// Owns the MPRIS name while music plays, and tells clients what
    /// changed. Lets it go when the music stops.
    fn sync_mpris(&mut self, cx: &mut Cx) {
        self.now_playing(cx);
        let on = self.music && self.play.is_some();
        let s = self.mpris_state();
        match (&mut self.mpris, on) {
            (Some((m, _)), true) => m.update(&s),
            (None, true) if !self.mpris_failed => match mpris::Mpris::start(&s) {
                Some(m) => {
                    let w = cx.watch(m.fd());
                    self.mpris = Some((m, w));
                }
                None => self.mpris_failed = true,
            },
            (None, true) => {}
            (Some(_), false) => {
                if let Some((_, w)) = self.mpris.take() {
                    cx.unwatch(w);
                }
                self.mpris_failed = false;
            }
            (None, false) => self.mpris_failed = false,
        }
    }

    /// The Now playing notice while music plays behind another app, with
    /// Pause or Play, and Next, as chips.
    fn now_playing(&mut self, cx: &mut Cx) {
        let playing = self.play.as_ref().map(|p| p.state == PlayState::Playing);
        let want = match playing {
            Some(on) if self.music && !cx.in_front() => {
                let (title, artist) = match &self.tags {
                    Some(t) => (t.title.clone(), t.artist.clone()),
                    None => (String::new(), String::new()),
                };
                let path = self.track_path().unwrap_or_default();
                Some((mpris::title_of(&title, &path), artist, on))
            }
            _ => None,
        };
        if want == self.posted {
            return;
        }
        match &want {
            Some((title, artist, on)) => {
                let toggle = if *on {
                    ("pause", "Pause")
                } else {
                    ("play", "Play")
                };
                let extra = Post {
                    actions: vec![toggle, ("next", "Next")],
                    ..Post::default()
                };
                cx.post_with(NOW_PLAYING, title, artist, extra);
            }
            None => cx.unpost(NOW_PLAYING),
        }
        self.posted = want;
    }

    /// A remote's button: the music queue, whatever is on screen.
    fn remote(&mut self, c: mpris::Control, cx: &mut Cx) {
        let state = self.play.as_ref().map(|p| p.state);
        match c {
            mpris::Control::Play if state == Some(PlayState::Paused) => self.resume_play(),
            mpris::Control::Play if state == Some(PlayState::Done) => {
                self.send(&Cmd::Seek(0));
                self.resume_play();
            }
            mpris::Control::Pause if state == Some(PlayState::Playing) => {
                self.send(&Cmd::Pause);
                if let Some(p) = &mut self.play {
                    p.state = PlayState::Paused;
                }
            }
            mpris::Control::PlayPause => {
                let c = if state == Some(PlayState::Playing) {
                    mpris::Control::Pause
                } else {
                    mpris::Control::Play
                };
                return self.remote(c, cx);
            }
            mpris::Control::Stop => self.stop_play(),
            mpris::Control::Next => self.skip(1, cx),
            mpris::Control::Previous => self.skip(-1, cx),
            mpris::Control::Seek(d) => {
                if let Some(p) = &self.play {
                    let to = (p.bar.pos_ms as i64 + d).max(0) as u64;
                    // A length not known yet holds nothing back.
                    let to = if p.bar.dur_ms > 0 {
                        to.min(p.bar.dur_ms)
                    } else {
                        to
                    };
                    self.send(&Cmd::Seek(to));
                }
            }
            mpris::Control::SetPosition(ms) => self.send(&Cmd::Seek(ms)),
            _ => {}
        }
        cx.redraw();
    }

    fn resume_play(&mut self) {
        self.send(&Cmd::Resume);
        if let Some(p) = &mut self.play {
            p.state = PlayState::Playing;
        }
    }

    /// Asks the helper to open the following track, so it starts the
    /// moment this one ends.
    fn ahead(&mut self) {
        let Some(i) = self.next_index() else {
            if let Some((id, _)) = self.next_track.take() {
                self.dropped_next = Some(id);
            }
            return;
        };
        let path = self.queue[i].path.clone();
        let id = self.id();
        // It takes the place of any the helper held.
        self.send(&Cmd::PlayNext { id, path });
        self.next_track = Some((id, i));
        self.dropped_next = None;
    }

    /// The queue's next track not known to kill the helper, round to the
    /// first while repeating. One song on repeat is its own next.
    fn next_index(&self) -> Option<usize> {
        let n = self.queue.len();
        (1..=n)
            .map(|k| self.qpos + k)
            .take_while(|&i| i < n || self.repeat_all)
            .map(|i| i % n)
            .find(|&i| !self.fails.contains_key(&self.queue[i].path))
    }

    /// The music goes on from the next track after one the helper died
    /// under, or stops.
    fn play_on(&mut self, cx: &mut Cx) {
        if let Some(i) = self.next_index() {
            self.qpos = i;
            self.track(cx);
        }
    }

    fn skip(&mut self, by: isize, cx: &mut Cx) {
        // Back from past a few seconds in: the start of this one.
        if by < 0 && self.play.as_ref().is_some_and(|p| p.bar.pos_ms > 3000) {
            self.send(&Cmd::Seek(0));
            return;
        }
        let Some(i) = skip_to(self.qpos, by, self.queue.len(), self.repeat_all) else {
            return;
        };
        self.stop_play();
        self.qpos = i;
        self.track(cx);
    }

    // ---- the helper's answers

    fn event(&mut self, e: Event, cx: &mut Cx) {
        // It answered: alive past its start.
        if !matches!(e, Event::Hello(_)) {
            self.crashes = 0;
        }
        match e {
            Event::Hello(_) => {}
            Event::Info { id, info } => {
                if let Some(a) = self.answered(id)
                    && let For::Probe(path) = a.what
                {
                    self.probed(path, info, cx);
                }
            }
            Event::Tags { id, tags } => {
                if let Some(a) = self.answered(id)
                    && matches!(a.what, For::Tags(ref p) if Some(p) == self.track_path().as_ref())
                {
                    self.tags = Some(tags);
                }
            }
            Event::Thumb { id, slot, seq, .. } | Event::View { id, slot, seq, .. } => {
                let pic = self
                    .helper
                    .as_ref()
                    .map(|h| Picture::read(h.ring(), slot, seq))
                    .unwrap_or_default();
                if let Some(a) = self.answered(id) {
                    self.picture(a, pic);
                }
            }
            Event::Fail { id, why } => {
                if let Some(a) = self.answered(id) {
                    match a.what {
                        For::Tile(p) => {
                            self.faces.insert(p, Picture::default());
                        }
                        For::Probe(p) | For::Full(p) => {
                            self.fails.insert(p, why);
                        }
                        For::Cover(_) | For::Tags(_) => {}
                    }
                }
            }
            Event::Frame { slot, seq, .. } => {
                if let Some(h) = &self.helper
                    && self.play.is_some()
                    && self.view == View::Player
                {
                    self.full.read_into(h.ring(), slot, seq);
                }
            }
            Event::Play {
                id,
                pos_ms,
                dur_ms,
                state,
                ..
            } => self.played(id, pos_ms, dur_ms, state, cx),
            Event::Slow { id, .. } => {
                if let Some(p) = &mut self.play
                    && p.id == id
                    && !p.slow
                {
                    p.slow = true;
                    cx.toast_tone(Tone::Warning, "Too heavy to play smoothly here");
                }
            }
            Event::PlayErr { id, why } => {
                // The next track won't open: the one after takes its place.
                if let Some((nid, i)) = self.next_track
                    && nid == id
                {
                    eprintln!("gh0st-media: next: {why}");
                    self.next_track = None;
                    let path = self.queue[i].path.clone();
                    self.fails.insert(path, Fail::Corrupt);
                    self.ahead();
                    return;
                }
                if self.play.as_ref().is_some_and(|p| p.id == id) {
                    eprintln!("gh0st-media: playing: {why}");
                    self.end_play();
                    cx.toast_tone(Tone::Critical, "Can't play this file");
                    cx.keep_awake(false);
                }
            }
        }
    }

    /// The ask an answer is for. Stale ones are dropped.
    fn answered(&mut self, id: u32) -> Option<Ask> {
        let a = self.asks.answered();
        self.next_ask();
        a.filter(|a| a.id == id)
    }

    fn probed(&mut self, path: PathBuf, info: Info, cx: &mut Cx) {
        let here = self.current().as_ref() == Some(&path);
        let kind = info.kind;
        let size = (info.w, info.h);
        self.fails.remove(&path);
        self.infos.insert(path.clone(), info);
        if !here || !matches!(self.view, View::Viewer | View::Player) {
            return;
        }
        // A name of no known type: what the file is decides.
        if files::look_of(&path).is_none() {
            let look = match kind {
                Kind::Video => Look::Video,
                Kind::Audio => Look::Sound,
                Kind::Image | Kind::Anim => Look::Picture,
            };
            let at = self.tiles.at();
            for e in self.entries.get_mut(at).into_iter().chain(&mut self.extra) {
                if e.path == path {
                    e.look = look;
                }
            }
            if look == Look::Sound {
                self.music(cx);
                return;
            }
        }
        self.pv.show(Some(size));
        match kind {
            Kind::Anim if self.play.is_none() => {
                self.forget();
                self.view = View::Player;
                self.start_play(cx, path, Flags::default());
            }
            Kind::Video if self.view == View::Viewer => {
                self.forget();
                self.view = View::Player;
                self.ask(For::Full(path));
            }
            _ => self.ask(For::Full(path)),
        }
    }

    fn picture(&mut self, a: Ask, pic: Picture) {
        match a.what {
            For::Tile(p) => {
                self.faces.insert(p, pic);
            }
            For::Full(p) => {
                // Only if it is still what the screen wants.
                let want = Cmd::View {
                    id: a.id,
                    w: self.m.width as u16,
                    h: self.m.height as u16,
                    zoom: self.pv.zoom(),
                    cx: self.pv.centre().0,
                    cy: self.pv.centre().1,
                    path: p.clone(),
                };
                if !pic.is_empty() {
                    self.fails.remove(&p);
                }
                if self.current().as_ref() == Some(&p) && a.cmd == want && self.frame_is_still() {
                    self.full = pic;
                }
            }
            For::Cover(p) => {
                if self.track_path().as_ref() == Some(&p) {
                    self.cover = pic;
                }
            }
            For::Probe(_) | For::Tags(_) => {}
        }
    }

    /// True while no video plays over the picture asked.
    fn frame_is_still(&self) -> bool {
        self.play.is_none() || self.view == View::Viewer
    }

    fn played(&mut self, id: u32, pos_ms: u64, dur_ms: u64, state: PlayState, cx: &mut Cx) {
        // This one ended and the helper went on to a track given up on.
        if self.dropped_next == Some(id) {
            self.stop_play();
            cx.keep_awake(false);
            return;
        }
        // The next track has begun.
        if let Some((nid, i)) = self.next_track
            && nid == id
        {
            self.next_track = None;
            self.qpos = i;
            if let Some(p) = &mut self.play {
                p.id = id;
                p.mark = None;
            }
            self.tags = None;
            self.cover = Picture::default();
            if let Some(path) = self.track_path() {
                if let Some(p) = &mut self.play {
                    p.path = path.clone();
                }
                self.ask(For::Tags(path.clone()));
                self.ask(For::Cover(path));
            }
            self.ahead();
        }
        let Some(p) = self.play.as_mut().filter(|p| p.id == id) else {
            return;
        };
        p.bar.pos_ms = pos_ms;
        p.bar.dur_ms = dur_ms;
        p.state = state;
        let path = p.path.clone();
        // It plays: a mark from a helper that died is past.
        self.fails.remove(&path);
        self.time_controls(cx);
        if state == PlayState::Done {
            cx.keep_awake(false);
            // Seen to the end: next time it starts over.
            self.resume.set(&path, dur_ms, dur_ms);
        }
    }

    fn gone(&mut self, cx: &mut Cx) {
        if let Some(w) = self.watch.take() {
            cx.unwatch(w);
        }
        self.helper = None;
        let asked = self.asks.asking().map(|a| a.what.clone());
        self.asks.clear();
        let music = self.music;
        let played = self.end_play();
        if self.quitting {
            return;
        }
        // What it was reading or playing may be what killed it: marked, so
        // nothing asks for it again on its own.
        match asked {
            Some(For::Tile(p)) => {
                self.faces.insert(p, Picture::default());
            }
            Some(For::Probe(p) | For::Full(p) | For::Tags(p) | For::Cover(p)) => {
                self.fails.entry(p).or_insert(Fail::Corrupt);
            }
            None => {}
        }
        if let Some(p) = &played {
            self.fails.entry(p.clone()).or_insert(Fail::Corrupt);
        }
        cx.keep_awake(false);
        self.crashes += 1;
        if self.crashes > RESTARTS {
            // It dies whatever it is asked: tried again when a folder opens.
            eprintln!("gh0st-media: the helper keeps stopping");
            self.missing = true;
            return;
        }
        self.launch(cx);
        if music && played.is_some() {
            self.play_on(cx);
        }
        match self.view {
            View::Grid => self.want_tiles(),
            View::Viewer | View::Player => self.ask_shown(),
            _ => {}
        }
    }

    /// The file on screen, asked again after a restart unless it is marked.
    fn ask_shown(&mut self) {
        let Some(p) = self.current().filter(|p| !self.fails.contains_key(p)) else {
            return;
        };
        if self.infos.contains_key(&p) {
            self.ask(For::Full(p));
        } else {
            self.ask(For::Probe(p));
        }
    }

    fn save(&self, cx: &mut Cx) {
        let s = cx.settings();
        s.set_str(
            key::SORT,
            if self.sort == Sort::Name {
                "name"
            } else {
                "newest"
            },
        );
        s.set_bool(key::SHUFFLE, self.shuffle);
        s.set_bool(key::REPEAT, self.repeat_all);
        s.set_int(key::HIDE, self.hide_s as i64);
    }

    fn load(&mut self, cx: &mut Cx) {
        let s = cx.settings();
        self.sort = if s.get_str(key::SORT) == Some("name") {
            Sort::Name
        } else {
            Sort::Newest
        };
        self.shuffle = s.get_bool(key::SHUFFLE).unwrap_or(false);
        self.repeat_all = s.get_bool(key::REPEAT).unwrap_or(false);
        self.hide_s = s
            .get_int(key::HIDE)
            .and_then(|n| u64::try_from(n).ok())
            .filter(|n| HIDES.contains(n))
            .unwrap_or(HIDE_S);
    }

    /// Asks the file chooser for pictures, videos or songs to show.
    fn open_file(&mut self, cx: &mut Cx) {
        let mut spec = PickSpec::open()
            .multiple()
            .filter("Pictures", &["image/*"])
            .filter("Video", &["video/*"])
            .filter("Music", &["audio/*"])
            .filter("All files", &["*"]);
        if self.view != View::Start && self.dir.is_dir() {
            spec = spec.starting_in(&self.dir);
        }
        self.asked = Some((cx.pick(spec), Asked::File));
    }

    /// Asks the file chooser for a folder to show in the grid.
    fn choose_folder(&mut self, cx: &mut Cx) {
        let mut spec = PickSpec::folder();
        if self.view != View::Start && self.dir.is_dir() {
            spec = spec.starting_in(&self.dir);
        }
        self.asked = Some((cx.pick(spec), Asked::Folder));
    }

    /// Opens the file the app was started for, in its folder.
    fn open_given(&mut self, path: PathBuf, cx: &mut Cx) {
        let path = std::path::absolute(&path).unwrap_or(path);
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        // Matched by name in the folder listed, however the path was put.
        let path = dir.join(path.file_name().unwrap_or_default());
        self.extra = files::entry(&path);
        self.open_dir(dir, 0, cx);
        if let Some(i) = self.entries.iter().position(|e| e.path == path) {
            self.tiles.select(i);
            self.open(cx);
            self.given = true;
        } else {
            cx.toast("That file isn't here any more");
        }
    }
}

impl Default for Media {
    fn default() -> Media {
        Media::new(None)
    }
}

/// Where Next (`by` 1) or Previous (-1) goes from `at` in a queue of `n`:
/// round while repeating, else nowhere past the last, and the first again
/// before it.
fn skip_to(at: usize, by: isize, n: usize, repeat: bool) -> Option<usize> {
    let (i, n) = (at as isize + by, n as isize);
    if n == 0 || (!repeat && i >= n) {
        None
    } else if repeat {
        Some(i.rem_euclid(n) as usize)
    } else {
        Some(i.max(0) as usize)
    }
}

/// Shuffles `q`, keeping `first` at the front: a small LCG seeded by `seed`.
fn shuffle_from(q: &mut [usize], first: usize, seed: u64) {
    let mut s = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407)
        | 1;
    for i in (1..q.len()).rev() {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1);
        let j = (s >> 33) as usize % (i + 1);
        q.swap(i, j);
    }
    if let Some(p) = q.iter().position(|&i| i == first) {
        q.swap(0, p);
    }
}

/// A song's cover on its page: square, as tall as the page lets it be.
fn cover_side(m: &Metrics) -> i32 {
    m.height - m.bar_h - m.hint_h - 2 * m.margin_v
}

/// A sound or subtitle track's word: track `n`, from 0, of `of`.
fn track_word(n: u32, of: u32) -> String {
    format!("{} of {of}", n + 1)
}

fn hide_word(s: u64) -> String {
    match s {
        0 => "Never".into(),
        s => format!("After {s} s"),
    }
}

fn speed_word(p: u16) -> String {
    match p {
        100 => "Normal".into(),
        p if p % 100 == 0 => format!("{}\u{d7}", p / 100),
        p => format!("{}\u{d7}", p as f32 / 100.0),
    }
}

impl Media {
    fn draw_start(&self, ui: &mut Ui) {
        let rows: Vec<Row> = self
            .places
            .iter()
            .zip(&self.counts)
            .map(|(p, n)| {
                let r = Row::link(p.name).icon(p.icon);
                if n.is_empty() {
                    r.disabled("not there")
                } else {
                    r.value(n)
                }
            })
            .collect();
        let mut rows = rows;
        rows.push(Row::link("Other folder").icon("folder-open"));
        ui.list(&self.start, &rows);
    }

    fn draw_grid(&self, ui: &mut Ui) {
        if self.entries.is_empty() {
            ui.message("images", "Nothing to show in this folder");
            return;
        }
        ui.pictures(&self.tiles, |i| {
            let e = &self.entries[i];
            let face = if e.look == Look::Folder {
                self.folder_faces.get(&e.path).cloned().flatten()
            } else {
                Some(e.path.clone())
            };
            let pic = face.as_ref().and_then(|f| self.faces.get(f));
            let thumb = match pic {
                Some(p) if !p.is_empty() => Thumb::picture(p),
                None if e.look == Look::Folder && face.is_none() => Thumb::icon("folder"),
                // A song with no cover: a note, not a fault.
                Some(_) if e.look == Look::Sound => Thumb::icon("music"),
                Some(_) if e.look != Look::Folder => Thumb::failed(),
                _ => Thumb::waiting(),
            };
            // A song with no cover already shows a note: no badge on it.
            let bare = pic.is_some_and(|p| p.is_empty());
            match e.look {
                Look::Folder => thumb.badge("folder"),
                Look::Video => thumb.badge("video"),
                Look::Sound if !bare => thumb.badge("music"),
                Look::Sound | Look::Picture => thumb,
            }
        });
    }

    /// A picture or a video on the whole screen: where it is in the
    /// folder, its details, a word when it failed, and a video's marks.
    fn draw_full(&self, ui: &mut Ui) {
        let Some(e) = self.entry() else {
            ui.viewer(&Viewer::new(&self.full));
            return;
        };
        let mut lines = Vec::new();
        if self.show_info {
            lines = vec![e.name.clone(), media::date(e.when), files::size(e.bytes)];
            if let Some(i) = self.infos.get(&e.path) {
                if i.w > 0 {
                    lines.push(format!("{}\u{d7}{}", i.w, i.h));
                }
                let codecs: Vec<&str> = [i.vcodec.as_str(), i.acodec.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect();
                if !codecs.is_empty() {
                    lines.push(codecs.join(", "));
                }
                if i.dur_ms > 0 {
                    lines.push(media::clock(i.dur_ms));
                }
            }
        }
        let bare = self.bare();
        let mut v = Viewer::new(&self.full)
            .place(if bare { "" } else { &self.context })
            .details(&lines)
            .zoom(&self.pv)
            .halves(Target::Command(LEFT), Target::Command(RIGHT));
        if let Some(f) = self.fails.get(&e.path) {
            v = v.failed(f.says());
        }
        if self.view == View::Player && !self.is_anim(&e.path) {
            let mark = match self.play.as_ref().map(|p| p.state) {
                Some(PlayState::Playing) => None,
                Some(PlayState::Paused) => Some("pause"),
                Some(PlayState::Done) => Some("rotate-cw"),
                None => Some("play"),
            };
            if let Some(name) = mark.filter(|_| !self.show_info) {
                v = v.mark(name, Target::Command(PLAY));
            }
            if let Some(p) = self.play.as_ref().filter(|_| !bare) {
                v = v.seek(Self::shown_bar(p), SEEK);
            }
        }
        ui.viewer(&v);
    }

    fn draw_music(&self, ui: &mut Ui) {
        let t = *ui.theme();
        let area = ui.area();
        if self.showing_queue {
            let names: Vec<String> = self
                .queue
                .iter()
                .map(|e| {
                    Path::new(&e.name)
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default()
                })
                .collect();
            let rows: Vec<Row> = names
                .iter()
                .enumerate()
                .map(|(i, n)| {
                    let r = Row::text(n).icon(if i == self.qpos { "volume-2" } else { "music" });
                    if i == self.qpos { r } else { r.dim() }
                })
                .collect();
            ui.list(&self.queue_list, &rows);
            return;
        }
        let c = ui.canvas();
        let m = t.m.margin;
        let side = cover_side(&t.m);
        let cover = Rect::new(area.x + m, area.y + t.m.margin_v, side, side);
        c.fill(cover, t.c.surface);
        if self.cover.is_empty() {
            let s = IconSize::Large as i32;
            icon::draw(
                c,
                "music",
                IconSize::Large,
                cover.x + (side - s) / 2,
                cover.y + (side - s) / 2,
                t.c.muted,
            );
        } else {
            self.cover.draw(c, cover);
        }
        let x = cover.right() + m;
        let w = area.right() - m - x;
        let name = self.current().map(|p| {
            p.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        let tags = self.tags.clone().unwrap_or_default();
        let title = if tags.title.is_empty() {
            name.unwrap_or_default()
        } else {
            tags.title.clone()
        };
        let line = t.m.line_h;
        let mut y = cover.y;
        let h = t.m.song_title_h;
        widgets::text_in(c, t.f.body_bold, Rect::new(x, y, w, h), &title, t.c.fg);
        y += h + t.m.song_title_gap;
        if !tags.artist.is_empty() {
            let h = t.m.song_artist_h;
            let r = Rect::new(x, y, w, h);
            widgets::text_in(c, t.f.body, r, &tags.artist, t.c.fg);
            y += h + t.m.song_artist_gap;
        }
        if !tags.album.is_empty() {
            let soft = widgets::soft(&t);
            widgets::text_in(c, t.f.small, Rect::new(x, y, w, line), &tags.album, soft);
            y += line;
        }
        let mut marks = vec![format!("{} of {}", self.qpos + 1, self.queue.len())];
        if self.shuffle {
            marks.push("Shuffle".into());
        }
        if self.repeat_all {
            marks.push("Repeat".into());
        }
        if let Some(p) = &self.play
            && SPEEDS[p.speed] != 100
        {
            marks.push(speed_word(SPEEDS[p.speed]));
        }
        let muted = t.c.muted;
        widgets::text_in(
            c,
            t.f.small,
            Rect::new(x, y, w, line),
            &marks.join("  "),
            muted,
        );
        if let Some(p) = &self.play {
            let bar = Rect::new(x, cover.bottom() - SeekBar::height_in(&t), w, line);
            Self::shown_bar(p).draw_in(c, &t, bar);
            if p.bar.dur_ms > 0 {
                ui.hit(p.bar.spot_in(&t, bar), Target::Raw(SEEK));
            }
        }
    }
}

impl Page for Media {
    fn title(&self) -> &str {
        match self.view {
            View::Grid => &self.dir_title,
            View::Music => "Music",
            _ => "Media",
        }
    }

    fn icon(&self) -> &str {
        "images"
    }

    fn context(&self) -> Option<&str> {
        match self.view {
            View::Grid => Some(self.context.as_str()),
            _ => None,
        }
    }

    fn about(&self) -> &str {
        "Pictures, video and music from the card. A helper decodes every \
         file, so one that is damaged can't take the app down."
    }

    /// Where the screen has room, under the grid: the selected file's
    /// date and size, with its pixels or length once probed. Always two
    /// lines, so the grid keeps its rows as the selection moves.
    fn detail(&self) -> Vec<(&str, String)> {
        let (View::Grid, Some(e)) = (self.view, self.entry()) else {
            return Vec::new();
        };
        let date = ("Date", media::date(e.when));
        if e.look == Look::Folder {
            return vec![date, ("Kind", "Folder".into())];
        }
        let mut size = vec![files::size(e.bytes)];
        if let Some(i) = self.infos.get(&e.path) {
            if i.w > 0 {
                size.push(format!("{}\u{d7}{}", i.w, i.h));
            }
            if i.dur_ms > 0 {
                size.push(media::clock(i.dur_ms));
            }
        }
        vec![date, ("Size", size.join(" \u{b7} "))]
    }

    fn bars(&self) -> Bars {
        match self.view {
            View::Start => Bars::top(),
            View::Grid => Bars::top().chip(6, Chip::new("list", self.sort.word()).runs(SORT)),
            View::Viewer => {
                let fill = if self.pv.fill() {
                    "minimize"
                } else {
                    "maximize"
                };
                Bars::actions()
                    .over()
                    .chip(
                        5,
                        Chip::new("zoom-out", "")
                            .runs(ZOOM_OUT)
                            .disabled(!self.pv.can_zoom_out()),
                    )
                    .chip(6, Chip::new(fill, "").runs(FILL).on(self.pv.fill()))
                    .chip(
                        7,
                        Chip::new("zoom-in", "")
                            .runs(ZOOM_IN)
                            .disabled(!self.pv.can_zoom_in()),
                    )
            }
            View::Player => {
                let main = match self.play.as_ref().map(|p| p.state) {
                    Some(PlayState::Playing) => Chip::new("pause", ""),
                    Some(PlayState::Done) => Chip::new("rotate-cw", ""),
                    _ => Chip::new("play", ""),
                };
                let idle = !self.seeking();
                // Out of sight, 5 to 7 still work.
                let bars = if self.bare() {
                    Bars::none()
                } else {
                    Bars::actions().over()
                };
                bars.chip(5, Chip::new("rewind", "").runs(BACK).disabled(idle))
                    .chip(6, main.main().runs(PLAY))
                    .chip(7, Chip::new("fast-forward", "").runs(AHEAD).disabled(idle))
            }
            View::Music => {
                let playing = self
                    .play
                    .as_ref()
                    .is_some_and(|p| p.state == PlayState::Playing);
                Bars::top()
                    .chip(5, Chip::new("skip-back", "Prev").runs(PREV))
                    .chip(
                        6,
                        Chip::new(
                            if playing { "pause" } else { "play" },
                            if playing { "Pause" } else { "Play" },
                        )
                        .main()
                        .runs(PLAY),
                    )
                    .chip(7, Chip::new("skip-forward", "Next").runs(NEXT))
            }
        }
    }

    fn frame_ms(&self) -> u64 {
        40
    }

    fn start(&mut self, cx: &mut Cx) {
        self.m = cx.theme().m;
        self.pv = PictureView::new(self.m.width, self.m.height);
        self.read_positions(cx);
        self.load(cx);
        self.launch(cx);
        self.show_start();
        if let Some(p) = self.opened.take() {
            self.open_given(p, cx);
        }
    }

    /// A file to show: the one the app was started with, or one another
    /// app opened here while this one runs.
    fn opened(&mut self, paths: &[PathBuf], cx: &mut Cx) {
        if let Some(p) = paths.first() {
            self.open_given(p.clone(), cx);
            cx.redraw();
        }
    }

    fn status(&self) -> Option<(&str, Tone)> {
        (self.music && self.view != View::Music).then_some(("Playing", Tone::Info))
    }

    /// The chooser's answer: the first file picked, with its folder's
    /// others, or the folder. Nothing picked changes nothing.
    fn picked(&mut self, pick: Pick, paths: Option<Vec<PathBuf>>, cx: &mut Cx) {
        let Some((asked, what)) = self.asked else {
            return;
        };
        if asked != pick {
            return;
        }
        self.asked = None;
        let Some(first) = paths.and_then(|p| p.into_iter().next()) else {
            return;
        };
        match what {
            Asked::File => {
                self.trail.clear();
                self.open_given(first, cx);
                // Picked here: Esc goes back to its folder, not away.
                self.given = false;
            }
            Asked::Folder => {
                self.trail.clear();
                self.open_dir(first, 0, cx);
            }
        }
        cx.redraw();
    }

    /// The helper's kept picture is the big thing: it goes unless it is on
    /// screen. Tile pictures away from the screen go too.
    fn low_memory(&mut self, _level: u8, _cx: &mut Cx) {
        if self.view != View::Viewer {
            self.send(&Cmd::Forget);
        }
        self.trim();
    }

    fn notice_action(&mut self, tag: &str, action: &str, cx: &mut Cx) {
        if tag != NOW_PLAYING {
            return;
        }
        let c = match action {
            "pause" => mpris::Control::Pause,
            "play" => mpris::Control::Play,
            "next" => mpris::Control::Next,
            _ => return,
        };
        self.remote(c, cx);
        self.sync_mpris(cx);
    }

    fn stop(&mut self, cx: &mut Cx) {
        cx.unpost(NOW_PLAYING);
        self.posted = None;
        self.stop_play();
        self.save_positions(cx);
        self.quitting = true;
        self.save(cx);
        self.send(&Cmd::Quit);
        if let Some((_, w, _)) = self.folder.take() {
            cx.unwatch(w);
        }
    }

    fn front(&mut self, front: bool, cx: &mut Cx) {
        // A pause ends a drag on the bar with no release: it seeks nowhere.
        if let Some(p) = self.play.as_mut().filter(|_| !front) {
            p.drag_ms = None;
        }
        self.now_playing(cx);
        if front {
            // A moving picture paused as the app left goes on.
            if self.view == View::Player && !self.seeking() {
                let paused = self
                    .play
                    .as_ref()
                    .is_some_and(|p| p.state == PlayState::Paused);
                if paused {
                    self.resume_play();
                }
            }
            self.read_positions(cx);
            // The folder may have changed meanwhile. With no watch on it,
            // it is read again each time.
            match self.view {
                View::Start => self.show_start(),
                View::Grid if self.stale || self.folder.is_none() => self.relist(),
                _ => {}
            }
            cx.redraw();
            return;
        }
        // Where a video got to, in case the app is not let back.
        if let Some(p) = self
            .play
            .as_ref()
            .filter(|p| !self.music && p.bar.dur_ms > 0)
        {
            let (path, pos, dur) = (p.path.clone(), p.bar.pos_ms, p.bar.dur_ms);
            self.resume.set(&path, pos, dur);
        }
        self.save_positions(cx);
        // Music plays on behind; a video and a slideshow stop.
        if !self.music && self.play.is_some() {
            self.send(&Cmd::Pause);
            if let Some(p) = &mut self.play {
                p.state = PlayState::Paused;
            }
        }
        if let Some(t) = self.slides.take() {
            cx.cancel(t);
        }
        self.show_controls(cx);
        cx.keep_awake(false);
    }

    fn ready(&mut self, watch: Watch, cx: &mut Cx) {
        let s = self.mpris_state();
        if let Some((m, w)) = &mut self.mpris
            && *w == watch
        {
            let controls = m.ready(&s);
            // The bus went: its fd would wake the loop for ever.
            if m.closed() {
                cx.unwatch(*w);
                self.mpris = None;
                self.mpris_failed = true;
            }
            for c in controls {
                self.remote(c, cx);
            }
            self.sync_mpris(cx);
            return;
        }
        if self.folder.as_ref().is_some_and(|(_, w, _)| *w == watch) {
            let c = self
                .folder
                .as_ref()
                .map(|(d, _, _)| d.changes())
                .unwrap_or_default();
            self.dir_changed(c, cx);
            return;
        }
        if self.watch != Some(watch) {
            return;
        }
        loop {
            let Some(h) = &self.helper else {
                return;
            };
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
        self.sync_mpris(cx);
        cx.redraw();
    }

    fn exited(&mut self, pid: i32, code: Option<i32>, cx: &mut Cx) {
        // Its link's hangup may have started another already.
        if self.helper.as_ref().and_then(Helper::pid) != Some(pid) {
            return;
        }
        if code != Some(0) && !self.quitting {
            eprintln!("gh0st-media: the helper exited: {code:?}");
        }
        self.gone(cx);
        self.sync_mpris(cx);
        cx.redraw();
    }

    fn timer(&mut self, t: Timer, cx: &mut Cx) {
        if self.controls_at == Some(t) {
            self.controls_at = None;
            self.controls_out = true;
            return;
        }
        if self.relist_at == Some(t) {
            self.relist_at = None;
            if self.stale && self.view == View::Grid && cx.in_front() {
                self.relist();
            }
            return;
        }
        if self.slides == Some(t) {
            let before = self.tiles.at();
            self.step(1, cx);
            if self.tiles.at() == before {
                // The end of the folder: the show is over.
                cx.cancel(t);
                self.slides = None;
                cx.keep_awake(false);
            }
        }
    }

    fn can_back(&self) -> bool {
        self.view != View::Start
    }

    fn back(&mut self, cx: &mut Cx) -> bool {
        match self.view {
            View::Start => true,
            View::Grid => {
                if let Some((dir, at)) = self.trail.pop() {
                    self.open_dir(dir, at, cx);
                } else {
                    self.show_start();
                }
                false
            }
            View::Music if self.showing_queue => {
                self.showing_queue = false;
                false
            }
            // Music plays on: behind the grid, or behind the app that opened
            // the song, while this one runs in the background.
            View::Music => {
                if std::mem::take(&mut self.given) {
                    cx.leave();
                    return false;
                }
                self.grid_again();
                false
            }
            View::Viewer | View::Player => {
                if !(self.music && self.view == View::Viewer) {
                    self.stop_play();
                }
                // Another app opened this file here: Esc goes back to it.
                if std::mem::take(&mut self.given) {
                    if self.music {
                        self.forget();
                        cx.leave();
                    } else {
                        cx.quit();
                    }
                    return false;
                }
                if let Some(t) = self.slides.take() {
                    cx.cancel(t);
                }
                cx.keep_awake(false);
                self.full = Picture::default();
                self.asks.retain(|a| matches!(a.what, For::Tile(_)));
                self.forget();
                self.grid_again();
                false
            }
        }
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if self.view == View::Player {
            self.show_controls(cx);
            return;
        }
        if self.view == View::Start {
            if let Some(Action::Open(i)) = self.start.key(key) {
                match self.places.get(i).cloned() {
                    Some(p) => {
                        self.trail.clear();
                        self.open_dir(p.path, 0, cx);
                    }
                    // The last row: any folder, through the file chooser.
                    None => self.choose_folder(cx),
                }
            }
            return;
        }
        if self.view == View::Music
            && self.showing_queue
            && let Some(Action::Open(i)) = self.queue_list.key(key)
        {
            self.showing_queue = false;
            self.stop_play();
            self.qpos = i;
            self.track(cx);
        }
    }

    /// The seek bar follows a drag, and the helper seeks once, on the
    /// release: one seek a drag, not one a mouse report. A press on a bare
    /// video only brings the controls back: what it was aimed at could not
    /// be seen.
    fn pointer(&mut self, e: &Pointer, cx: &mut Cx) -> bool {
        if self.view == View::Player {
            let bare = self.bare();
            self.show_controls(cx);
            if bare && e.kind == PointerKind::Press {
                return true;
            }
        }
        let on_bar = e.target == Some(Target::Raw(SEEK));
        let Some(p) = self.play.as_mut() else {
            return false;
        };
        // A drag whose release went elsewhere, under the menu, ends here.
        if e.kind == PointerKind::Press {
            p.drag_ms = None;
        }
        match e.kind {
            PointerKind::Press | PointerKind::Move if on_bar && p.bar.dur_ms > 0 => {
                p.drag_ms = Some((p.bar.dur_ms as f32 * e.fraction()) as u64);
                true
            }
            // The release lands wherever the pointer is: it ends the drag
            // on or off the bar.
            PointerKind::Release => match p.drag_ms.take() {
                Some(at) => {
                    self.seek_to(at);
                    true
                }
                None => false,
            },
            // The mouse went mid-drag: the bar goes back, with no seek.
            PointerKind::Cancel => p.drag_ms.take().is_some(),
            _ => false,
        }
    }

    fn commands(&self, c: &mut Commands) {
        let arrows = |c: &mut Commands, l: &'static str, r: &'static str| {
            c.add(Command::action(LEFT, l).keys("z").keys_only().repeats());
            c.add(Command::action(RIGHT, r).keys("c").keys_only().repeats());
        };
        match self.view {
            View::Start => {}
            View::Grid => {
                c.arrows([LEFT, RIGHT, UP, DOWN], ["Left", "Right", "Up", "Down"]);
                c.add(Command::action(OPEN, "Open").keys("Enter").keys_only());
                c.add(
                    Command::choice(SORT, "Sort", self.sort.word())
                        .options(SORTS.map(Sort::word))
                        .keys("s"),
                );
                c.add(Command::action(SLIDES, "Slideshow").keys("p"));
            }
            View::Viewer => {
                let moves = self.pv.moves();
                if moves {
                    c.arrows(
                        [LEFT, RIGHT, UP, DOWN],
                        ["Look left", "Look right", "Look up", "Look down"],
                    );
                } else {
                    arrows(c, "Previous", "Next");
                }
                c.add(Command::action(INFO, "Details").keys("Enter"));
                c.add(Command::toggle(FILL, "Fill the screen", self.pv.fill()).keys("Space"));
                c.add(Command::action(ZOOM_OUT, "Zoom out").keys_only());
                c.add(Command::action(ZOOM_IN, "Zoom in").keys_only());
                c.add(Command::toggle(SLIDES, "Slideshow", self.slides.is_some()).keys("p"));
            }
            View::Player => {
                let (l, r) = if self.seeking() {
                    ("Back 10 s", "Ahead 10 s")
                } else {
                    ("Previous", "Next")
                };
                arrows(c, l, r);
                let play = match self.play.as_ref().map(|p| p.state) {
                    Some(PlayState::Playing) => "Pause",
                    Some(PlayState::Done) => "Play again",
                    _ => "Play",
                };
                c.add(Command::action(PLAY, play).keys("Enter"));
                c.add(Command::action(BACK, "Back 10 s").keys_only());
                c.add(Command::action(AHEAD, "Ahead 10 s").keys_only());
                self.play_commands(c);
                c.add(Command::action(INFO, "Details").keys("i"));
                // A show that came to a moving picture or a video.
                if self.slides.is_some() {
                    c.add(Command::toggle(SLIDES, "Slideshow", true).keys("p"));
                }
            }
            View::Music => {
                c.add(Command::action(PLAY, "Play or pause").keys("Enter Space"));
                c.add(Command::action(OPEN_FILE, "Open file").keys("o").opens());
                c.add(Command::action(PREV, "Previous").keys("z").repeats());
                c.add(Command::action(NEXT, "Next").keys("c").repeats());
                c.add(Command::action(BACK, "Back 10 s").keys("x").keys_only());
                c.add(Command::action(AHEAD, "Ahead 10 s").keys("f").keys_only());
                c.add(Command::action(QUEUE, "Queue").keys("q").opens());
                c.add(Command::toggle(SHUFFLE, "Shuffle", self.shuffle).keys("s"));
                c.add(Command::toggle(REPEAT, "Repeat", self.repeat_all).keys("r"));
                self.play_commands(c);
            }
        }
        c.group("Files");
        if self.view != View::Music {
            c.add(Command::action(OPEN_FILE, "Open file").keys("o").opens());
        }
        c.add(
            Command::action(CHOOSE_FOLDER, "Choose folder")
                .keys("g")
                .opens(),
        );
    }

    fn command(&mut self, id: u32, step: Step, cx: &mut Cx) {
        match (self.view, id) {
            (_, OPEN_FILE) => self.open_file(cx),
            (_, CHOOSE_FOLDER) => self.choose_folder(cx),
            (View::Grid, LEFT | RIGHT | UP | DOWN) => {
                let (dx, dy) = match id {
                    LEFT => (-1, 0),
                    RIGHT => (1, 0),
                    UP => (0, -1),
                    _ => (0, 1),
                };
                if self.tiles.step(dx, dy) {
                    self.want_tiles();
                }
            }
            (View::Grid, OPEN) => self.open(cx),
            (View::Grid, SORT) => {
                let sort = match step {
                    Step::Nth(k) => SORTS[k.min(SORTS.len() - 1)],
                    _ if self.sort == Sort::Newest => Sort::Name,
                    _ => Sort::Newest,
                };
                if sort == self.sort {
                    return;
                }
                self.sort = sort;
                let at = self.entry().map(|e| e.path.clone());
                self.open_dir(self.dir.clone(), 0, cx);
                if let Some(i) = at.and_then(|p| self.entries.iter().position(|e| e.path == p)) {
                    self.tiles.select(i);
                    self.want_tiles();
                }
                self.save(cx);
            }
            (View::Grid | View::Viewer | View::Player, SLIDES) => {
                if let Some(t) = self.slides.take() {
                    cx.cancel(t);
                    cx.keep_awake(false);
                } else {
                    if self.view == View::Grid {
                        // From the first picture or video here on.
                        let from = self.tiles.at();
                        let Some(i) = (from..self.entries.len())
                            .find(|&i| matches!(self.entries[i].look, Look::Picture | Look::Video))
                        else {
                            return;
                        };
                        self.tiles.select(i);
                        self.show(cx);
                    }
                    self.slides = Some(cx.every(SLIDE_MS));
                    cx.keep_awake(true);
                }
            }
            (View::Viewer, LEFT | RIGHT | UP | DOWN) if self.pv.moves() => {
                let (dx, dy) = match id {
                    LEFT => (-1, 0),
                    RIGHT => (1, 0),
                    UP => (0, -1),
                    _ => (0, 1),
                };
                if self.pv.pan(dx, dy)
                    && let Some(p) = self.current()
                {
                    self.ask(For::Full(p));
                }
            }
            (View::Viewer | View::Player, LEFT | RIGHT) if !self.seeking() => {
                self.step(if id == LEFT { -1 } else { 1 }, cx)
            }
            (View::Viewer, ZOOM_IN | ZOOM_OUT | FILL) => {
                let moved = match id {
                    ZOOM_IN => self.pv.zoom_in(),
                    ZOOM_OUT => self.pv.zoom_out(),
                    _ => {
                        self.pv.set_fill(!self.pv.fill());
                        true
                    }
                };
                if moved && let Some(p) = self.current() {
                    self.ask(For::Full(p));
                }
            }
            (_, INFO) => self.show_info = !self.show_info,
            (View::Player | View::Music, PLAY) => self.play_pause(cx),
            (View::Player, LEFT | BACK) | (View::Music, BACK) => self.seek(false),
            (View::Player, RIGHT | AHEAD) | (View::Music, AHEAD) => self.seek(true),
            (View::Music, PREV) => self.skip(-1, cx),
            (View::Music, NEXT) => self.skip(1, cx),
            (View::Music, QUEUE) => {
                self.showing_queue = true;
                self.queue_list.select(self.qpos);
            }
            (View::Music, SHUFFLE) => {
                self.shuffle = !self.shuffle;
                self.order_queue(self.track_path());
                if self.music {
                    self.ahead();
                }
                self.save(cx);
            }
            (View::Music, REPEAT) => {
                self.repeat_all = !self.repeat_all;
                if self.music {
                    self.ahead();
                }
                self.save(cx);
            }
            (_, SPEED) => {
                if let Some(p) = &mut self.play {
                    p.speed = match step {
                        Step::Nth(k) => k.min(SPEEDS.len() - 1),
                        Step::Prev => p.speed.saturating_sub(1),
                        _ => (p.speed + 1).min(SPEEDS.len() - 1),
                    };
                    let s = SPEEDS[p.speed];
                    self.send(&Cmd::Speed(s));
                }
            }
            (_, AUDIO | SUBS) => self.tracks(id, step),
            (_, MARK_A) => {
                if let Some(p) = &mut self.play {
                    p.mark = Some(p.bar.pos_ms);
                    p.bar.repeat = None;
                }
            }
            (_, MARK_B) => {
                if let Some(p) = &mut self.play
                    && let Some(a) = p.mark.take().filter(|&a| p.bar.pos_ms > a)
                {
                    p.bar.repeat = Some((a, p.bar.pos_ms));
                    let r = p.bar.repeat;
                    self.send(&Cmd::Repeat(r));
                }
            }
            (_, NO_REPEAT) => {
                if let Some(p) = &mut self.play {
                    p.bar.repeat = None;
                    p.mark = None;
                }
                self.send(&Cmd::Repeat(None));
            }
            (_, STEP) => self.send(&Cmd::Step),
            (_, HIDE) => {
                let at = HIDES.iter().position(|&s| s == self.hide_s).unwrap_or(0);
                let n = HIDES.len();
                self.hide_s = HIDES[match step {
                    Step::Nth(k) => k.min(n - 1),
                    Step::Prev => (at + n - 1) % n,
                    _ => (at + 1) % n,
                }];
                self.save(cx);
            }
            _ => {}
        }
        if self.view == View::Player {
            self.show_controls(cx);
        }
    }

    fn draw(&self, ui: &mut Ui) {
        if self.missing && self.view != View::Start {
            let why = if self.crashes > RESTARTS {
                "The media helper keeps stopping"
            } else {
                "The media helper is missing"
            };
            ui.message("triangle-alert", why);
            return;
        }
        match self.view {
            View::Start => self.draw_start(ui),
            View::Grid => self.draw_grid(ui),
            View::Viewer | View::Player => self.draw_full(ui),
            View::Music => self.draw_music(ui),
        }
    }
}

impl Media {
    /// Speed, tracks and A to B, for a video or a song.
    fn play_commands(&self, c: &mut Commands) {
        let Some(p) = &self.play else {
            return;
        };
        let info = self.infos.get(&p.path);
        c.group("Playing");
        c.add(
            Command::choice(SPEED, "Speed", speed_word(SPEEDS[p.speed]))
                .options(SPEEDS.map(speed_word)),
        );
        if self.view == View::Player && self.seeking() {
            c.add(
                Command::choice(HIDE, "Hide controls", hide_word(self.hide_s))
                    .options(HIDES.map(hide_word)),
            );
        }
        if let Some(i) = info.filter(|i| i.audio > 1) {
            let a = track_word(p.audio.unwrap_or(0), i.audio);
            let all = (0..i.audio).map(|n| track_word(n, i.audio));
            c.add(Command::choice(AUDIO, "Sound track", a).options(all));
        }
        if let Some(i) = info.filter(|i| i.subs > 0) {
            let word = |s: Option<u32>| s.map_or("Off".to_string(), |n| track_word(n, i.subs));
            let all = std::iter::once(None).chain((0..i.subs).map(Some)).map(word);
            c.add(Command::choice(SUBS, "Subtitles", word(p.subs)).options(all));
        }
        if p.mark.is_some() {
            c.add(Command::action(MARK_B, "Repeat to here").keys("b"));
        } else {
            c.add(Command::action(MARK_A, "Repeat from here").keys("a"));
        }
        if p.bar.repeat.is_some() {
            c.add(Command::action(NO_REPEAT, "Stop repeating"));
        }
        if self.view == View::Player {
            c.add(
                Command::action(STEP, "Next picture")
                    .keys("n")
                    .enabled(p.state != PlayState::Playing),
            );
        }
    }

    /// Steps or picks the sound or subtitle track; the helper opens it
    /// again there.
    fn tracks(&mut self, id: u32, step: Step) {
        let Some(p) = &mut self.play else {
            return;
        };
        let Some(info) = self.infos.get(&p.path) else {
            return;
        };
        let to = |i: u32, n: u32| match step {
            Step::Nth(k) => u32::try_from(k).unwrap_or(u32::MAX).min(n - 1),
            Step::Prev => (i + n - 1) % n,
            _ => (i + 1) % n,
        };
        if id == AUDIO && info.audio > 1 {
            p.audio = Some(to(p.audio.unwrap_or(0), info.audio));
        } else if id == SUBS && info.subs > 0 {
            // Off, then each track, round.
            let at = p.subs.map_or(0, |s| s + 1);
            p.subs = to(at, info.subs + 1).checked_sub(1);
        }
        let cmd = Cmd::Tracks {
            audio: p.audio.map_or(-1, |a| a as i32),
            subs: p.subs.map_or(-1, |s| s as i32),
        };
        self.send(&cmd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shuffle_starts_with_the_song_picked() {
        let mut q: Vec<usize> = (0..9).collect();
        shuffle_from(&mut q, 4, 9);
        assert_eq!(q[0], 4);
        let mut sorted = q.clone();
        sorted.sort();
        assert_eq!(sorted, (0..9).collect::<Vec<_>>());
    }

    #[test]
    fn next_stops_at_the_last_song_unless_repeating() {
        assert_eq!(skip_to(1, 1, 2, false), None);
        assert_eq!(skip_to(1, 1, 2, true), Some(0));
        assert_eq!(skip_to(0, 1, 1, true), Some(0), "one song on repeat");
        assert_eq!(skip_to(0, -1, 2, false), Some(0), "the first again");
        assert_eq!(skip_to(0, -1, 3, true), Some(2));
        assert_eq!(skip_to(0, 1, 0, true), None);
    }

    #[test]
    fn speeds_read_as_words() {
        assert_eq!(speed_word(100), "Normal");
        assert_eq!(speed_word(200), "2\u{d7}");
        assert_eq!(speed_word(150), "1.5\u{d7}");
    }
}
