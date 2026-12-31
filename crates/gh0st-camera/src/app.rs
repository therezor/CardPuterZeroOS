//! The camera: one page in three views. The viewfinder keeps the action bar
//! (chips on 5 to 7, the menu on 8) and fills the rest: a 4:3 picture
//! between two labelled rails for photos, a 16:9 one for video. Review
//! shows what was shot, under the OS bars. docs/camera.md has the keys and
//! the design. Gallery shows every shot as a grid of tiles; Enter opens
//! one on the whole screen, where a photo zooms to its own pixels and a
//! video plays. Scan reads a QR code: a Wi-Fi network goes to Settings and
//! a web address to the app that opens it, both through the portal.

use crate::files::{self, Kind, Shot};
use crate::helper::{Helper, Source};
use crate::proto::{Cmd, Event, Fault, Mode, Playing, State, VideoSize};
use gh0st_app::Slider;
use gh0st_app::media::{
    self, AskQueue, Picture, PictureView, SeekBar, Thumb, Viewer, clock, plate, plate_text,
    plate_text_right,
};
use gh0st_app::prelude::*;
use gh0st_core::uri;
use gh0st_ui::icon::{self, IconSize};
use gh0st_ui::theme::{
    CONTROL_PLATE, FINDER_GRID, Metrics, ON_PICTURE, PANEL_OFF, PICTURE_PLATE, SHUTTER_FLASH,
};
use gh0st_ui::{Canvas, Color, Rect, Theme, widgets};
use std::collections::HashMap;
use std::path::PathBuf;

pub mod key {
    pub const MODE: &str = "gh0st.camera.mode";
    pub const VIDEO: &str = "gh0st.camera.video";
    pub const TIMER: &str = "gh0st.camera.timer";
    pub const GRID: &str = "gh0st.camera.grid";
    pub const QUALITY: &str = "gh0st.camera.quality";
    pub const RAW: &str = "gh0st.camera.raw";
    pub const MIC: &str = "gh0st.camera.mic";
    /// The sound server's source, or empty for Auto.
    pub const MIC_SOURCE: &str = "gh0st.camera.mic_source";
    pub const FLICKER: &str = "gh0st.camera.flicker";
    pub const SOUNDS: &str = "gh0st.camera.sounds";
    /// A film look's id, `standard` for none.
    pub const LOOK: &str = "gh0st.camera.look";
}

const SHOOT: u32 = 1;
const MODE: u32 = 2;
const ZOOM: u32 = 3;
const EV: u32 = 4;
const GALLERY: u32 = 5;
const TIMER: u32 = 6;
const GRID: u32 = 7;
const QUALITY: u32 = 8;
const RAW: u32 = 9;
/// The helper can't write a DNG yet (docs/camera.md, Missing). Until it
/// can, the menu doesn't offer it.
const RAW_BUILT: bool = false;
const VIDEO: u32 = 10;
const MIC: u32 = 11;
const FLICKER: u32 = 12;
const PREV: u32 = 13;
const NEXT: u32 = 14;
const FULL: u32 = 15;
const LIGHT: u32 = 16;
const LESS: u32 = 17;
const MORE: u32 = 18;
const UP: u32 = 19;
const DOWN: u32 = 20;
const ZOOM_OUT: u32 = 21;
const ZOOM_IN: u32 = 22;
const INFO: u32 = 23;
const PLAY: u32 = 24;
const BACK: u32 = 25;
const AHEAD: u32 = 26;
const MIC_SOURCE: u32 = 27;
const DELETE: u32 = 28;
const SOUNDS: u32 = 29;
const LOOK: u32 = 30;
/// A pointer press on a video's seek bar, as `Target::Raw`.
const SEEK: u32 = 31;
/// A pointer press on the light's slider.
const EV_SLIDER: u32 = 32;
const SCAN: u32 = 33;
/// The question about a scanned web address.
const ASK_LINK: u32 = 1;

/// Nobody aims at a code for longer: the screen may go dark then.
const SCAN_AWAKE_MS: u64 = 180_000;
const SCAN_HINT: &str = "Point it at a QR code";
const SCAN_AGAIN: &str = "Already read. Aim away and back";

/// How long recording waits for its start sound, so the film doesn't catch
/// it: the shell's sound player takes up to 190 ms to open, and the beep
/// lasts 140.
const REC_LEAD_MS: u64 = 350;

/// How far the arrows and 5 and 7 move a video.
const SEEK_MS: u64 = 5000;

/// The gallery grid: columns, and rows on screen.
const ZOOMS: [(f32, &str); 7] = [
    (1.0, "1\u{d7}"),
    (1.25, "1.25\u{d7}"),
    (1.5, "1.5\u{d7}"),
    (2.0, "2\u{d7}"),
    (2.5, "2.5\u{d7}"),
    (3.0, "3\u{d7}"),
    (4.0, "4\u{d7}"),
];
/// Exposure in thirds of a stop.
const EVS: [(f32, &str); 13] = [
    (-2.0, "\u{2212}2"),
    (-1.667, "\u{2212}1.7"),
    (-1.333, "\u{2212}1.3"),
    (-1.0, "\u{2212}1"),
    (-0.667, "\u{2212}0.7"),
    (-0.333, "\u{2212}0.3"),
    (0.0, "\u{b1}0"),
    (0.333, "+0.3"),
    (0.667, "+0.7"),
    (1.0, "+1"),
    (1.333, "+1.3"),
    (1.667, "+1.7"),
    (2.0, "+2"),
];
const EV_ZERO: usize = 6;
const TIMERS: [u8; 3] = [0, 3, 10];
/// The Timer row's words, one for each of TIMERS.
const TIMER_WORDS: [&str; 3] = ["Off", "3 s", "10 s"];
const MODES: [&str; 2] = ["Photo", "Video"];
const SIZES: [(VideoSize, &str); 2] = [
    (VideoSize::Sharp1080, "1080p sharp"),
    (VideoSize::Wide720, "720p wide"),
];
const MAINS: [&str; 2] = ["50 Hz", "60 Hz"];
/// Photos that may wait to be saved, as the helper's MAX_PENDING: a press
/// while the last one saves still shoots.
const MAX_SAVING: usize = 2;
/// JPEG quality: Fine, Normal.
const QUALITIES: [(u8, &str); 2] = [(95, "Fine"), (85, "Normal")];
/// Film looks for photos: the helper's ids (camd/look.cpp) and their names.
const LOOKS: [(&str, &str); 9] = [
    ("standard", "Off"),
    ("slide", "Slide"),
    ("neg", "Neg"),
    ("vivid", "Vivid"),
    ("soft", "Soft"),
    ("cine", "Cine"),
    ("amber", "Amber"),
    ("mono", "Mono"),
    ("faded", "Faded"),
];

/// The title and the line that ask about a web address. The end of a host
/// says whose site it is, so a long one keeps it in the title, and stands
/// whole below in place of the address.
fn link_question(host: &str, url: &str) -> (String, String) {
    const TITLE: usize = 20;
    const LINE: usize = 26;
    // Addresses are ASCII (`uri::web_host`).
    let end = host.len().checked_sub(TITLE).and_then(|at| host.get(at..));
    match end {
        Some(end) if host.len() > TITLE => {
            let lines: Vec<&str> = (0..host.len())
                .step_by(LINE)
                .filter_map(|at| host.get(at..host.len().min(at + LINE)))
                .collect();
            (format!("Open \u{2026}{end}?"), lines.join(" "))
        }
        _ => (format!("Open {host}?"), url.to_string()),
    }
}

/// A saved look's place in LOOKS: one we don't know is none.
fn look_of(id: Option<&str>) -> usize {
    LOOKS.iter().position(|l| Some(l.0) == id).unwrap_or(0)
}

#[derive(Clone, Debug, PartialEq)]
enum Phase {
    /// The helper is starting; no frame yet.
    Starting,
    Live,
    /// The camera can't be used: why.
    Failed(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Finder,
    /// Every shot, a grid of tiles.
    Gallery,
    /// One shot on the whole screen, zoomable.
    Full,
    /// The viewfinder for a QR code.
    Scan,
}

/// What a picture asked of the helper is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum For {
    /// The last shot, in the viewfinder's rail.
    Last,
    Tile,
    Full,
}

/// One picture asked of the helper. It answers in order, so the one in
/// flight is always the next answer.
#[derive(Clone, Debug)]
struct Ask {
    what: For,
    path: PathBuf,
    cmd: Cmd,
}

struct Rec {
    ms: u64,
}

/// A video playing in the full view.
struct Playback {
    pos_ms: u64,
    dur_ms: u64,
    /// Where a drag on the bar is: the bar shows it, and the helper seeks
    /// there once, on the release.
    drag_ms: Option<u64>,
    state: Playing,
}

pub struct Camera {
    source: Source,
    dir: PathBuf,
    helper: Option<Helper>,
    watch: Option<Watch>,
    phase: Phase,
    state: State,
    view: View,
    video: bool,
    size: VideoSize,
    zoom: usize,
    ev: usize,
    timer: usize,
    grid: bool,
    quality: usize,
    /// Which of LOOKS photos take.
    look: usize,
    raw: bool,
    mic: bool,
    /// The microphone picked, empty for Auto, and the ones there are once
    /// asked: asking starts the sound server, so only the menu does.
    mic_source: String,
    mics: Option<Vec<(String, String)>>,
    /// A step of the Microphone row waiting for that answer.
    mic_step: Option<Step>,
    flicker60: bool,
    /// The shutter and recording sounds, while System sounds are on too.
    sounds: bool,
    /// The light control is open over the picture: 5 and 7 are − and +.
    light: bool,
    frame: Picture,
    /// The newest shot, small, for the rail.
    last: Option<PathBuf>,
    last_pic: Picture,
    /// Tiles drawn so far, by path. An empty one could not be drawn.
    tiles_pic: HashMap<PathBuf, Picture>,
    asks: AskQueue<Ask>,
    tiles: gh0st_app::Tiles,
    full_pic: Picture,
    /// The full view's zoom and place over the photo's own size.
    full: PictureView,
    /// The screen's metrics, from the theme once the page starts.
    m: Metrics,
    info: bool,
    /// Photos sent to the helper and not yet saved, by path. It keeps two
    /// at most.
    saving: Vec<PathBuf>,
    /// A press while the sensor took the last photo: it shoots once the
    /// preview is back.
    queued: bool,
    flash: bool,
    rec: Option<Rec>,
    /// Recording starts when this fires, after its sound.
    rec_wait: Option<Timer>,
    play: Option<Playback>,
    count: Option<(u8, Timer)>,
    free: Option<u64>,
    shots: Vec<Shot>,
    context: String,
    /// What the scanner says under its picture.
    hint: &'static str,
    /// The scanner stops keeping the screen on when this fires.
    scan_awake: Option<Timer>,
    /// The scanned web address the user is asked about.
    link: Option<String>,
    /// The code handed over last: still in view on the way back, it is
    /// passed over once.
    used: Option<String>,
    quitting: bool,
}

impl Camera {
    pub fn new() -> Camera {
        Camera::with(Source::from_env(), crate::helper::default_dir())
    }

    /// A camera over `source`, saving into `dir`: for tests and mockups.
    pub fn with(source: Source, dir: PathBuf) -> Camera {
        let panel = gh0st_ui::Theme::default().m;
        Camera {
            source,
            dir,
            helper: None,
            watch: None,
            phase: Phase::Starting,
            state: State::Off,
            view: View::Finder,
            video: false,
            size: VideoSize::Sharp1080,
            zoom: 0,
            ev: EV_ZERO,
            timer: 0,
            grid: false,
            quality: 0,
            look: 0,
            raw: false,
            mic: true,
            mic_source: String::new(),
            mics: None,
            mic_step: None,
            flicker60: false,
            sounds: true,
            light: false,
            frame: Picture::default(),
            last: None,
            last_pic: Picture::default(),
            tiles_pic: HashMap::new(),
            asks: AskQueue::new(),
            tiles: gh0st_app::Tiles::fitting(&panel),
            full_pic: Picture::default(),
            full: PictureView::new(panel.width, panel.height),
            m: panel,
            info: false,
            saving: Vec::new(),
            queued: false,
            flash: false,
            rec: None,
            rec_wait: None,
            play: None,
            count: None,
            free: None,
            shots: Vec::new(),
            context: String::new(),
            hint: SCAN_HINT,
            scan_awake: None,
            link: None,
            used: None,
            quitting: false,
        }
    }

    fn mode(&self) -> Mode {
        if self.view == View::Scan {
            Mode::Scan
        } else if self.video {
            Mode::Video(self.size)
        } else {
            Mode::Photo
        }
    }

    fn send(&self, cmd: Cmd) {
        if let Some(h) = &self.helper {
            h.send(&cmd);
        }
    }

    fn load(&mut self, cx: &mut Cx) {
        let s = cx.settings();
        self.video = s.get_str(key::MODE) == Some("video");
        if s.get_str(key::VIDEO) == Some("720") {
            self.size = VideoSize::Wide720;
        }
        let t = s.get_int(key::TIMER).unwrap_or(0);
        self.timer = TIMERS.iter().position(|&v| v as i64 == t).unwrap_or(0);
        self.grid = s.get_bool(key::GRID).unwrap_or(false);
        self.quality = (s.get_str(key::QUALITY) == Some("normal")) as usize;
        self.look = look_of(s.get_str(key::LOOK));
        self.raw = RAW_BUILT && s.get_bool(key::RAW).unwrap_or(false);
        self.mic = s.get_bool(key::MIC).unwrap_or(true);
        self.mic_source = s.get_str(key::MIC_SOURCE).unwrap_or("").to_string();
        self.flicker60 = s.get_int(key::FLICKER) == Some(60);
        self.sounds = s.get_bool(key::SOUNDS).unwrap_or(true);
    }

    fn launch(&mut self, cx: &mut Cx) {
        let h = match Helper::start(&self.source, (self.m.width * self.m.height) as usize) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("gh0st-camera: helper: {e}");
                self.phase = Phase::Failed("The camera helper is missing");
                return;
            }
        };
        self.watch = Some(cx.watch(h.fd()));
        if let Some(pid) = h.pid() {
            cx.adopt(pid);
        }
        self.helper = Some(h);
        self.send(Cmd::Hello);
        self.send(Cmd::Set(
            "quality".into(),
            QUALITIES[self.quality].0.to_string(),
        ));
        self.send(Cmd::Set(
            "flicker".into(),
            if self.flicker60 { "60" } else { "50" }.into(),
        ));
        self.send(Cmd::Set("look".into(), LOOKS[self.look].0.into()));
        self.restart();
    }

    /// Sends the mode and the controls, then starts the stream.
    fn restart(&mut self) {
        self.send(Cmd::Mode(self.mode()));
        // The scanner sees all it can, in the light the camera picks.
        let (zoom, ev) = match self.view {
            View::Scan => (0, EV_ZERO),
            _ => (self.zoom, self.ev),
        };
        self.send(Cmd::Set("zoom".into(), ZOOMS[zoom].0.to_string()));
        self.send(Cmd::Set("ev".into(), EVS[ev].0.to_string()));
        self.send(Cmd::Start);
    }

    fn refresh(&mut self) {
        self.free = files::free_mb(&self.dir);
        self.shots = files::list(&self.dir);
    }

    fn want_last_thumb(&mut self) {
        self.last = self.shots.first().map(|s| s.path.clone());
        if let Some(p) = self.last.clone() {
            let t = thumb_size(&self.m);
            self.ask(For::Last, p, t, 1.0, (0.5, 0.5));
        } else {
            self.last_pic = Picture::default();
        }
    }

    /// Asks for a picture. A newer full view replaces one still waiting; a
    /// tile already drawn or on its way isn't asked twice.
    fn ask(&mut self, what: For, path: PathBuf, size: (u16, u16), zoom: f32, centre: (f32, f32)) {
        match what {
            For::Full => self.asks.retain(|a| a.what != For::Full),
            For::Tile => {
                let same = |a: &Ask| a.what == For::Tile && a.path == path;
                if self.tiles_pic.contains_key(&path) || self.asks.has(same) {
                    return;
                }
            }
            For::Last => self.asks.retain(|a| a.what != For::Last),
        }
        let cmd = Cmd::Thumb {
            path: path.to_string_lossy().into_owned(),
            w: size.0,
            h: size.1,
            zoom,
            cx: centre.0,
            cy: centre.1,
        };
        self.asks.push(Ask { what, path, cmd });
        self.next_ask();
    }

    fn next_ask(&mut self) {
        if let Some(cmd) = self.asks.take_next().map(|a| a.cmd.clone()) {
            self.send(cmd);
        }
    }

    /// The tiles on screen and the row past it, asked for if not drawn.
    fn want_tiles(&mut self) {
        let (first, n) = self.tiles.window();
        let size = (self.m.thumb_w, self.m.thumb_h);
        let end = (first + n + self.tiles.cols()).min(self.shots.len());
        for i in first..end {
            let p = self.shots[i].path.clone();
            self.ask(
                For::Tile,
                p,
                (size.0 as u16, size.1 as u16),
                1.0,
                (0.5, 0.5),
            );
        }
        self.context = format!("{} of {}", self.tiles.at() + 1, self.shots.len());
    }

    /// The full view of the selected shot, at the zoom and place it is at.
    fn want_full(&mut self) {
        let Some(s) = self.shots.get(self.tiles.at()) else {
            return;
        };
        let p = s.path.clone();
        let m = &{ self.m };
        self.ask(
            For::Full,
            p,
            (m.width as u16, m.height as u16),
            self.full.zoom(),
            self.full.centre(),
        );
        self.context = format!("{} of {}", self.tiles.at() + 1, self.shots.len());
    }

    /// Shows the selected shot whole, fitted.
    fn open_full(&mut self) {
        self.stop_play();
        self.view = View::Full;
        self.full_pic = Picture::default();
        let size = self
            .shots
            .get(self.tiles.at())
            .filter(|s| s.kind == Kind::Photo)
            .and_then(|s| files::jpeg_size(&s.path));
        self.full.show(size);
        self.want_full();
    }

    fn shoot(&mut self, cx: &mut Cx) {
        if self.phase != Phase::Live {
            return;
        }
        if self.video {
            if self.rec.is_some() {
                self.send(Cmd::RecStop);
                return;
            }
            if self.cancel_wait(cx) {
                return;
            }
        } else if self.saving.len() >= MAX_SAVING {
            return;
        } else if self.state != State::Preview {
            self.queued = true;
            return;
        }
        self.free = files::free_mb(&self.dir);
        if self.free.is_some_and(|f| f < files::MIN_FREE_MB) {
            cx.toast_tone(Tone::Warning, "The card is full");
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&self.dir) {
            eprintln!("gh0st-camera: {}: {e}", self.dir.display());
            cx.toast_tone(Tone::Critical, "Can't save to the card");
            return;
        }
        if self.video {
            if self.sound(Sound::RecStart, cx) {
                self.rec_wait = Some(cx.after(REC_LEAD_MS));
            } else {
                self.start_rec();
            }
            return;
        }
        if TIMERS[self.timer] > 0 && self.count.is_none() {
            let t = cx.every(1000);
            self.count = Some((TIMERS[self.timer], t));
            self.sound(Sound::Count, cx);
            return;
        }
        self.take(cx);
    }

    fn start_rec(&mut self) {
        let path = files::fresh(&self.dir, "VID", "mp4", files::now(), &[]);
        let cmd = Cmd::RecStart {
            path: path.to_string_lossy().into_owned(),
            mic: self.mic,
            source: self.mic_source.clone(),
        };
        // REC shows only for a start the helper was given.
        if self.helper.as_ref().is_some_and(|h| h.send(&cmd)) {
            self.rec = Some(Rec { ms: 0 });
        }
    }

    /// A recording waiting for its start sound doesn't start.
    fn cancel_wait(&mut self, cx: &mut Cx) -> bool {
        match self.rec_wait.take() {
            Some(t) => {
                cx.cancel(t);
                true
            }
            None => false,
        }
    }

    fn take(&mut self, cx: &mut Cx) {
        self.sound(Sound::Shutter, cx);
        let path = files::fresh(&self.dir, "CAM", "jpg", files::now(), &self.saving);
        self.send(Cmd::Shoot {
            path: path.to_string_lossy().into_owned(),
            raw: self.raw,
        });
        self.saving.push(path);
        self.flash = true;
    }

    /// The self-timer and a press waiting on the preview don't shoot. True
    /// if the timer was counting.
    fn cancel_count(&mut self, cx: &mut Cx) -> bool {
        self.queued = false;
        match self.count.take() {
            Some((_, t)) => {
                cx.cancel(t);
                true
            }
            None => false,
        }
    }

    fn event(&mut self, e: Event, cx: &mut Cx) {
        match e {
            Event::Hello { .. } => {}
            Event::State(s) => {
                self.state = s;
                if s == State::Preview && self.phase == Phase::Starting {
                    self.phase = Phase::Live;
                }
                if s == State::Preview
                    && std::mem::take(&mut self.queued)
                    && self.view == View::Finder
                {
                    self.shoot(cx);
                }
            }
            Event::Frame { slot, seq, .. } if self.play.is_some() => {
                if let Some(h) = &self.helper {
                    self.full_pic.read_into(h.ring(), slot, seq);
                }
            }
            Event::Frame { slot, seq, .. } => {
                if let Some(h) = &self.helper
                    && self.frame.read_into(h.ring(), slot, seq)
                {
                    self.flash = false;
                    if self.phase == Phase::Starting {
                        self.phase = Phase::Live;
                    }
                }
            }
            Event::Shot { path, result } => {
                self.saving
                    .retain(|p| p.as_path() != std::path::Path::new(&path));
                match result {
                    Ok(_) => {
                        self.refresh();
                        self.last = Some(PathBuf::from(&path));
                        self.want_last_thumb();
                    }
                    Err(e) => {
                        eprintln!("gh0st-camera: {path}: {e}");
                        cx.toast_tone(Tone::Critical, "The photo wasn't saved");
                    }
                }
            }
            Event::Rec { ms, .. } => {
                if let Some(r) = &mut self.rec {
                    r.ms = ms;
                }
                self.free = files::free_mb(&self.dir);
                if self.free.is_some_and(|f| f < files::MIN_FREE_MB) {
                    self.send(Cmd::RecStop);
                    cx.toast_tone(Tone::Warning, "The card is full");
                }
            }
            Event::RecDone { .. } => {
                // After the file is shut, so the film doesn't end on it.
                if self.rec.is_some() {
                    self.sound(Sound::RecStop, cx);
                }
                self.rec = None;
                self.refresh();
                self.want_last_thumb();
            }
            Event::Thumb {
                path, slot, seq, ..
            } => {
                let pic = self
                    .helper
                    .as_ref()
                    .map(|h| Picture::read(h.ring(), slot, seq))
                    .unwrap_or_default();
                self.answered(&path, pic);
            }
            Event::NoThumb { path } => self.answered(&path, Picture::default()),
            Event::Qr(text) => self.scanned(text, cx),
            Event::NoMic(why) => {
                eprintln!("gh0st-camera: no microphone: {why}");
                cx.toast_tone(Tone::Warning, "Recording without sound");
            }
            Event::Mics(all) => {
                self.mics = Some(all);
                if let Some(step) = self.mic_step.take() {
                    self.step_mic(step);
                    self.save(cx);
                }
            }
            Event::Play {
                pos_ms,
                dur_ms,
                state,
            } => {
                if let Some(p) = &mut self.play {
                    (p.pos_ms, p.dur_ms, p.state) = (pos_ms, dur_ms, state);
                }
            }
            Event::PlayErr(why) => {
                eprintln!("gh0st-camera: playing: {why}");
                self.play = None;
                cx.toast_tone(Tone::Critical, "Can't play this video");
            }
            Event::Error(f) => {
                self.cancel_wait(cx);
                let why = match f {
                    Fault::NoCamera => "No camera on this device",
                    Fault::NoMemory => "Not enough memory for the camera",
                    Fault::Busy => "Another app is using the camera",
                    Fault::NoRecord => {
                        self.rec = None;
                        cx.toast_tone(Tone::Warning, "This camera can't record");
                        return;
                    }
                    Fault::NoScan => {
                        cx.toast_tone(Tone::Warning, "The QR reader is missing");
                        if self.view == View::Scan {
                            self.close_scan(cx);
                        }
                        return;
                    }
                    Fault::Io(e) => {
                        eprintln!("gh0st-camera: {e}");
                        self.rec = None;
                        self.saving.clear();
                        self.queued = false;
                        cx.toast_tone(Tone::Critical, "Can't save to the card");
                        return;
                    }
                    Fault::Other(e) => {
                        eprintln!("gh0st-camera: {e}");
                        "The camera stopped"
                    }
                };
                self.cancel_count(cx);
                self.phase = Phase::Failed(why);
            }
        }
    }

    /// The helper's answer to the picture in flight.
    fn answered(&mut self, path: &str, pic: Picture) {
        let Some(a) = self.asks.answered() else {
            return;
        };
        if a.path.to_string_lossy() == path {
            match a.what {
                For::Last if self.last.as_ref() == Some(&a.path) => self.last_pic = pic,
                For::Tile => {
                    self.tiles_pic.insert(a.path, pic);
                }
                // Only if it is still what the screen wants: the same shot,
                // zoom and place.
                For::Full if self.view == View::Full => {
                    let now = self.shots.get(self.tiles.at()).map(|s| &s.path);
                    if now == Some(&a.path)
                        && a.cmd
                            == (Cmd::Thumb {
                                path: path.into(),
                                w: self.m.width as u16,
                                h: self.m.height as u16,
                                zoom: self.full.zoom(),
                                cx: self.full.centre().0,
                                cy: self.full.centre().1,
                            })
                    {
                        self.full_pic = pic;
                    }
                }
                _ => {}
            }
        }
        self.next_ask();
    }

    fn gone(&mut self, cx: &mut Cx) {
        if let Some(w) = self.watch.take() {
            cx.unwatch(w);
        }
        self.helper = None;
        self.asks.clear();
        self.rec = None;
        // Nothing will answer a shot, and nothing should beep for one.
        self.cancel_wait(cx);
        self.cancel_count(cx);
        self.saving.clear();
        self.queued = false;
        if !self.quitting && !matches!(self.phase, Phase::Failed(_)) {
            self.phase = Phase::Failed("The camera stopped");
        }
    }

    fn open_review(&mut self, cx: &mut Cx) {
        self.refresh();
        if self.shots.is_empty() {
            cx.toast("Nothing shot yet");
            return;
        }
        // A self-timer or a recording waiting on its beep would go off
        // behind the gallery.
        self.cancel_count(cx);
        self.cancel_wait(cx);
        self.tiles = gh0st_app::Tiles::fitting(&self.m);
        self.tiles.set_len(self.shots.len());
        self.view = View::Gallery;
        // The sensor rests while you look back.
        self.send(Cmd::Stop);
        self.want_tiles();
    }

    /// Plays the video on screen, or pauses it, or plays it again.
    fn play_pause(&mut self) {
        let Some(s) = self.shots.get(self.tiles.at()) else {
            return;
        };
        if s.kind != Kind::Video {
            return;
        }
        match self.play.as_ref().map(|p| p.state) {
            None => {
                let m = &{ self.m };
                self.send(Cmd::Play {
                    path: s.path.to_string_lossy().into_owned(),
                    w: m.width as u16,
                    h: m.height as u16,
                });
                self.play = Some(Playback {
                    pos_ms: 0,
                    dur_ms: 0,
                    drag_ms: None,
                    state: Playing::Playing,
                });
            }
            Some(Playing::Playing) => {
                self.send(Cmd::PlayPause);
                if let Some(p) = &mut self.play {
                    p.state = Playing::Paused;
                }
            }
            Some(Playing::Paused | Playing::Done) => {
                self.send(Cmd::PlayResume);
                if let Some(p) = &mut self.play {
                    p.state = Playing::Playing;
                }
            }
        }
    }

    fn seek(&mut self, ahead: bool) {
        let Some(p) = &mut self.play else {
            return;
        };
        let to = if ahead {
            p.pos_ms + SEEK_MS
        } else {
            p.pos_ms.saturating_sub(SEEK_MS)
        };
        p.pos_ms = if p.dur_ms > 0 { to.min(p.dur_ms) } else { to };
        let at = p.pos_ms;
        self.send(Cmd::PlaySeek(at));
    }

    /// The video size's place in SIZES.
    fn size_at(&self) -> usize {
        SIZES.iter().position(|s| s.0 == self.size).unwrap_or(0)
    }

    /// Sets the light to stop `i` of EVS.
    fn set_ev(&mut self, i: usize) {
        self.ev = i;
        self.send(Cmd::Set("ev".into(), EVS[self.ev].0.to_string()));
    }

    /// Goes to `at`, where a drag on the bar was let go.
    fn seek_to(&mut self, at: u64) {
        let Some(p) = &mut self.play else {
            return;
        };
        p.pos_ms = at.min(p.dur_ms);
        let at = p.pos_ms;
        self.send(Cmd::PlaySeek(at));
    }

    /// Ends playing; the sound stream closes with it.
    fn stop_play(&mut self) {
        if self.play.take().is_some() {
            self.send(Cmd::PlayStop);
        }
    }

    /// The video on screen, in the full view.
    fn on_video(&self) -> bool {
        self.view == View::Full
            && self
                .shots
                .get(self.tiles.at())
                .is_some_and(|s| s.kind == Kind::Video)
    }

    /// The Microphone row's word.
    fn mic_label(&self) -> String {
        if self.mic_source.is_empty() {
            return "Auto".into();
        }
        let named = self.mics.as_ref().and_then(|all| {
            all.iter()
                .find(|(n, _)| *n == self.mic_source)
                .map(|(_, d)| d.clone())
        });
        named.unwrap_or_else(|| {
            let s = self.mic_source.trim_start_matches("alsa_input.");
            s.split('.').next().unwrap_or(s).to_string()
        })
    }

    /// Auto, then each microphone there is, round. A pick counts in the
    /// same order.
    fn step_mic(&mut self, step: Step) {
        let mut all = vec![String::new()];
        all.extend(self.mics.iter().flatten().map(|(n, _)| n.clone()));
        let i = all.iter().position(|n| *n == self.mic_source).unwrap_or(0);
        let n = all.len();
        let next = match step {
            Step::Nth(k) => k.min(n - 1),
            Step::Prev => (i + n - 1) % n,
            _ => (i + 1) % n,
        };
        self.mic_source = all[next].clone();
    }

    /// The Microphone row's full list, once the microphones are known:
    /// asking starts the sound server, so until then Enter steps.
    fn mic_options(&self) -> Option<Vec<String>> {
        let all = self.mics.as_ref()?;
        let mut words = vec!["Auto".to_string()];
        words.extend(all.iter().map(|(_, d)| d.clone()));
        Some(words)
    }

    fn open_scan(&mut self, cx: &mut Cx) {
        if self.rec.is_some() || self.view != View::Finder {
            return;
        }
        self.cancel_count(cx);
        self.cancel_wait(cx);
        self.light = false;
        self.hint = SCAN_HINT;
        self.used = None;
        self.view = View::Scan;
        self.scan_awake(cx);
        self.frame = Picture::default();
        self.send(Cmd::Stop);
        self.restart();
    }

    /// The scanner keeps the screen on from now, for a while.
    fn scan_awake(&mut self, cx: &mut Cx) {
        if let Some(t) = self.scan_awake.replace(cx.after(SCAN_AWAKE_MS)) {
            cx.cancel(t);
        }
    }

    /// Back to the viewfinder.
    fn close_scan(&mut self, cx: &mut Cx) {
        if let Some(t) = self.scan_awake.take() {
            cx.cancel(t);
        }
        cx.keep_awake(true);
        self.view = View::Finder;
        self.frame = Picture::default();
        self.send(Cmd::Stop);
        self.restart();
    }

    /// A code came into view. The scanner stays open for the next one.
    fn scanned(&mut self, text: String, cx: &mut Cx) {
        if self.view != View::Scan || self.link.is_some() {
            return;
        }
        // The helper tells it again once it was out of view.
        if self.used.take().is_some_and(|u| u == text) {
            self.hint = SCAN_AGAIN;
            return;
        }
        if uri::scheme(&text).as_deref() == Some("wifi") {
            // Checked here too: the reason shows while the user still aims.
            if let Err(why) = gh0st_core::wifi_code::parse(&text) {
                self.hint = why;
                return;
            }
            self.sound(Sound::Select, cx);
            self.hint = SCAN_HINT;
            // Settings asks before it joins.
            cx.open_uri(&text);
            self.used = Some(text);
        } else if let Some(host) = uri::web_host(&text) {
            self.sound(Sound::Select, cx);
            let (title, line) = link_question(host, &text);
            let d = Dialog::confirm(&title, &line).yes("open");
            self.hint = SCAN_HINT;
            self.send(Cmd::Stop);
            self.link = Some(text);
            cx.ask(ASK_LINK, d);
        } else {
            self.hint = "Not a Wi-Fi code or a web link";
        }
    }

    fn close_review(&mut self) {
        self.stop_play();
        self.view = View::Finder;
        self.full_pic = Picture::default();
        self.asks.retain(|a| a.what == For::Last);
        self.refresh();
        self.want_last_thumb();
        self.restart();
    }

    fn delete(&mut self, cx: &mut Cx) {
        let Some(s) = self.shots.get(self.tiles.at()).cloned() else {
            return;
        };
        if let Err(e) = std::fs::remove_file(&s.path) {
            eprintln!("gh0st-camera: {}: {e}", s.path.display());
            cx.toast_tone(Tone::Critical, "Can't delete it");
            return;
        }
        let _ = std::fs::remove_file(s.path.with_extension("dng"));
        if let Some(poster) = files::poster(&s.path) {
            let _ = std::fs::remove_file(poster);
        }
        self.tiles_pic.remove(&s.path);
        self.stop_play();
        self.refresh();
        if self.shots.is_empty() {
            self.close_review();
            return;
        }
        self.tiles.set_len(self.shots.len());
        if self.view == View::Full {
            self.open_full();
        } else {
            self.want_tiles();
        }
    }

    /// The next or the previous shot, in the full view.
    fn step(&mut self, by: isize) {
        if self.tiles.step(by, 0) {
            self.open_full();
        }
    }

    fn save(&self, cx: &mut Cx) {
        let s = cx.settings();
        s.set_str(key::MODE, if self.video { "video" } else { "photo" });
        s.set_str(key::VIDEO, self.size.token());
        s.set_int(key::TIMER, TIMERS[self.timer] as i64);
        s.set_bool(key::GRID, self.grid);
        s.set_str(
            key::QUALITY,
            if self.quality == 1 { "normal" } else { "fine" },
        );
        s.set_str(key::LOOK, LOOKS[self.look].0);
        if RAW_BUILT {
            s.set_bool(key::RAW, self.raw);
        }
        s.set_bool(key::MIC, self.mic);
        s.set_str(key::MIC_SOURCE, &self.mic_source);
        s.set_int(key::FLICKER, if self.flicker60 { 60 } else { 50 });
        s.set_bool(key::SOUNDS, self.sounds);
    }

    /// One of the camera's sounds, while the user has them on here and in
    /// Settings. True if it was asked for.
    fn sound(&self, s: Sound, cx: &mut Cx) -> bool {
        let on = self.sounds && cx.settings().config().sounds();
        if on {
            cx.sound(s);
        }
        on
    }
}

impl Default for Camera {
    fn default() -> Camera {
        Camera::new()
    }
}

/// The viewfinder's 4:3 picture: as tall as the screen, and no wider than
/// leaves each rail its `rail_w`, so a 4:3 screen keeps its rails.
fn finder_size(m: &Metrics) -> (i32, i32) {
    let (w, h) = (m.height * 4 / 3, m.height);
    let room = m.width - 2 * m.rail_w;
    if w <= room {
        (w, h)
    } else {
        (room, (room * 3 + 3) / 4)
    }
}

/// Where marks on the picture and in the rails must stop: the buttons lie
/// over the last `hint_h` rows.
fn foot(m: &Metrics) -> i32 {
    m.height - m.hint_h
}

/// A rail beside the 4:3 picture.
fn rail_w(m: &Metrics) -> i32 {
    (m.width - finder_size(m).0) / 2
}

/// The preview the helper draws: the picture's own size. Video is 16:9,
/// as tall as the screen and no wider.
pub fn preview_size(m: &Metrics, video: bool) -> (i32, i32) {
    if !video {
        let (w, h) = finder_size(m);
        return (w & !1, h);
    }
    let w = (m.height * 16 / 9).min(m.width) & !1;
    (w, (w * 9 + 15) / 16)
}

/// The rail's last-shot picture: 4:3 inside the rail's margins.
fn thumb_size(m: &Metrics) -> (u16, u16) {
    let w = rail_w(m) - 2 * m.rail_shot_in;
    (w as u16, (w * 3 / 4) as u16)
}

/// Where the preview goes: 4:3 between the rails, or 16:9 across, above
/// the action bar.
fn preview_rect(t: &Theme, video: bool) -> Rect {
    let (w, h) = preview_size(&t.m, video);
    Rect::new((t.m.width - w) / 2, (t.m.height - h) / 2, w, h)
}

impl Camera {
    fn draw_finder(&self, ui: &mut Ui) {
        let t = *ui.theme();
        let t = &t;
        let p = preview_rect(t, self.video);
        let c = ui.canvas();
        c.fill(p, PANEL_OFF);
        self.frame.draw(c, p);
        if self.frame.w == 0 && self.phase == Phase::Starting {
            widgets::text_centre(c, t.f.small, p, "Starting\u{2026}", ON_PICTURE);
        }
        if self.grid {
            let ink = ON_PICTURE;
            for i in 1..3 {
                c.fill_alpha(Rect::new(p.x + p.w * i / 3, p.y, 1, p.h), ink, FINDER_GRID);
                c.fill_alpha(Rect::new(p.x, p.y + p.h * i / 3, p.w, 1), ink, FINDER_GRID);
            }
        }
        if self.flash {
            c.fill_alpha(p, ON_PICTURE, SHUTTER_FLASH);
        }
        if let Some((n, _)) = self.count {
            let s = n.to_string();
            let f = t.f.big;
            let side = f.measure("10") + 2 * t.m.count_pad;
            let r = Rect::new(p.x + (p.w - side) / 2, p.y + (p.h - side) / 2, side, side);
            plate(c, r);
            widgets::text_centre(c, f, r, &s, ON_PICTURE);
        }
        if self.video {
            self.draw_video_marks(c, t, p);
        } else {
            self.draw_rails(ui);
        }
        if self.light {
            self.draw_light(ui, p);
        }
    }

    /// One control in a rail from `x0`: its icon, its value, and the keys
    /// that move it. A pointer press on its icon or value runs `target`,
    /// and on a key presses it. Returns the next free row.
    #[allow(clippy::too_many_arguments)]
    fn rail_control(
        ui: &mut Ui,
        x0: i32,
        y: i32,
        icon_name: &str,
        value: &str,
        set: bool,
        keys: &str,
        target: Target,
    ) -> i32 {
        let t = *ui.theme();
        let rw = rail_w(&t.m);
        let line = t.m.line_h;
        let s = IconSize::Small as i32;
        let c = ui.canvas();
        icon::draw(
            c,
            icon_name,
            IconSize::Small,
            x0 + (rw - s) / 2,
            y,
            t.c.muted,
        );
        let ink = if set { t.c.accent } else { t.c.fg };
        let vy = y + s + t.m.rail_icon_gap;
        let words = Rect::new(x0, vy, rw, line);
        widgets::text_centre(c, t.f.small_bold, words, value, ink);
        ui.hit(Rect::new(x0, y, rw, vy + line - y), target);
        let pw = widgets::pills_w(&t, keys);
        let py = vy + line + t.m.rail_pills_gap;
        ui.pills(x0 + (rw - pw) / 2, py, keys);
        py + t.m.pill_h
    }

    /// An icon and a few words in an ink, centred in a rail; a pointer
    /// press on it runs `target`.
    fn rail_mark(ui: &mut Ui, x0: i32, y: i32, mark: (&str, &str, Color), target: Target) {
        let (icon_name, word, ink) = mark;
        let t = *ui.theme();
        let rw = rail_w(&t.m);
        let s = IconSize::Small as i32;
        let gap = t.m.rail_mark_gap;
        let w = s + gap + t.f.small.measure(word);
        let x = x0 + (rw - w) / 2;
        let line = t.m.line_h;
        let c = ui.canvas();
        icon::draw(c, icon_name, IconSize::Small, x, y + (line - s) / 2, ink);
        let words = Rect::new(x + s + gap, y, w - s - gap, line);
        widgets::text_in(c, t.f.small, words, word, ink);
        ui.hit(Rect::new(x0, y, rw, line), target);
    }

    fn draw_rails(&self, ui: &mut Ui) {
        let t = *ui.theme();
        let t = &t;
        let rw = rail_w(&t.m);
        let h = t.m.height;
        let x0 = t.m.width - rw;
        let c = ui.canvas();
        c.fill(Rect::new(0, 0, rw, h), t.c.bg);
        c.fill(Rect::new(x0, 0, rw, h), t.c.bg);
        let line = t.m.line_h;
        let s = IconSize::Small as i32;
        let top = t.m.margin_v + t.m.rail_top;
        // Left: zoom, the look, and the last shot over its button on 4.
        let zoom = ZOOMS[self.zoom].1;
        let y = Self::rail_control(
            ui,
            0,
            top,
            "zoom-in",
            zoom,
            self.zoom != 0,
            "z c",
            Target::Command(ZOOM),
        );
        let look = LOOKS[self.look].1;
        let y = y + t.m.rail_gap;
        let set = self.look != 0;
        Self::rail_control(ui, 0, y, "film", look, set, "l", Target::Command(LOOK));
        let (tw, th) = thumb_size(&t.m);
        let box_ = Rect::new(
            (rw - tw as i32) / 2,
            foot(&t.m) - th as i32 - t.m.margin_v,
            tw as i32,
            th as i32,
        );
        let c = ui.canvas();
        if self.last_pic.w > 0 {
            self.last_pic.draw(c, box_);
        } else {
            c.fill(box_, t.c.surface);
        }
        if !self.saving.is_empty() {
            plate(c, box_);
            widgets::text_centre(c, t.f.small_bold, box_, "\u{2026}", ON_PICTURE);
        }
        ui.hit(box_, Target::Command(GALLERY));
        // Right: the mode and the photos left, the light over its button
        // on 7, then the timer and grid when on.
        let mut y = top;
        let c = ui.canvas();
        let x = x0 + (rw - s) / 2;
        icon::draw(c, "camera", IconSize::Small, x, y, t.c.accent);
        y += s + t.m.rail_icon_gap;
        if let Some(f) = self.free {
            let ink = if f < files::MIN_FREE_MB + 4 * files::PHOTO_MB {
                t.c.warning
            } else {
                t.c.muted
            };
            let words = Rect::new(x0, y, rw, line);
            widgets::text_centre(c, t.f.small, words, &files::left(f, Kind::Photo), ink);
        }
        y += line + t.m.rail_gap;
        let ev = EVS[self.ev].1;
        let set = self.ev != EV_ZERO;
        let light = Target::Command(LIGHT);
        let y = Self::rail_control(ui, x0, y, "sun", ev, set, "x f", light);
        let mut y = y + t.m.rail_marks_gap;
        if TIMERS[self.timer] > 0 {
            let word = format!("{}s", TIMERS[self.timer]);
            let mark = ("timer", word.as_str(), t.c.accent);
            Self::rail_mark(ui, x0, y, mark, Target::Command(TIMER));
            y += line;
        }
        if self.grid {
            let mark = ("layout-grid", "", t.c.muted);
            Self::rail_mark(ui, x0, y, mark, Target::Command(GRID));
        }
    }

    /// The light control over the foot of the picture: − and + are on the
    /// chips below it, Esc closes it.
    fn draw_light(&self, ui: &mut Ui, p: Rect) {
        let t = *ui.theme();
        let m = t.m.margin;
        let (pad, gap) = (t.m.plate_pad, t.m.slider_gap);
        let s = IconSize::Small as i32;
        let h = t.m.slider_h;
        let r = Rect::new(p.x + m, foot(&t.m) - m - h, p.w - 2 * m, h);
        let c = ui.canvas();
        c.fill_alpha(r, PICTURE_PLATE, CONTROL_PLATE);
        let cy = r.y + h / 2;
        icon::draw(c, "sun", IconSize::Small, r.x + pad, cy - s / 2, ON_PICTURE);
        let value = EVS[self.ev].1;
        let vw = t.f.small_bold.measure("\u{2212}1.7") + gap;
        let ew = widgets::pills_w(&t, "Esc");
        let esc_x = r.right() - pad - ew;
        ui.pills(esc_x, cy - t.m.pill_h / 2, "Esc");
        let vx = esc_x - t.m.block_gap - vw;
        let words = Rect::new(vx, r.y, vw, h);
        widgets::text_centre(ui.canvas(), t.f.small_bold, words, value, ON_PICTURE);
        // −2 to +2, a tick at 0.
        let x1 = r.x + pad + s + gap;
        let track = Rect::new(x1, r.y, vx - gap - x1, h);
        ui.slider(track, &self.ev_slider(), ON_PICTURE, EV_SLIDER);
    }

    /// The light as a slider: −2 to +2, its tick at 0.
    fn ev_slider(&self) -> Slider {
        Slider::new(EVS.len(), self.ev).tick(EV_ZERO)
    }

    fn draw_video_marks(&self, c: &mut Canvas, t: &Theme, p: Rect) {
        let h = t.m.height;
        c.fill(Rect::new(0, 0, p.x, h), t.c.bg);
        c.fill(Rect::new(p.right(), 0, t.m.width - p.right(), h), t.c.bg);
        let m = t.m.margin;
        let y = t.m.margin_v;
        let size = match self.size {
            VideoSize::Sharp1080 => "1080p",
            VideoSize::Wide720 => "720p",
        };
        let r = plate_text(c, t, p.x + m, y, size, ON_PICTURE);
        let pad = t.m.plate_pad;
        if !self.mic {
            let s = IconSize::Small as i32;
            let mr = Rect::new(r.right() + t.m.gap, r.y, s + 2 * pad, r.h);
            plate(c, mr);
            let iy = mr.y + (mr.h - s) / 2;
            icon::draw(c, "volume-x", IconSize::Small, mr.x + pad, iy, ON_PICTURE);
        }
        if let Some(rec) = &self.rec {
            // A dot, then the time: as a plate of words, the dot first.
            let s = clock(rec.ms);
            let f = t.f.small_bold;
            let d = 2 * t.m.rec_dot_r;
            let w = 2 * pad + d + t.m.plate_gap + f.measure(&s);
            let r = Rect::new(p.x + (p.w - w) / 2, y, w, t.m.plate_h);
            plate(c, r);
            let cy = r.y as f32 + r.h as f32 / 2.0;
            let dot = (r.x + pad + t.m.rec_dot_r) as f32;
            c.circle(dot, cy, t.m.rec_dot_r as f32, t.c.critical);
            let tx = r.x + pad + d + t.m.plate_gap;
            let words = Rect::new(tx, r.y, r.right() - pad - tx, r.h);
            widgets::text_in(c, f, words, &s, ON_PICTURE);
        } else if let Some(f) = self.free {
            let s = files::left(f, Kind::Video);
            plate_text_right(c, t, p.right() - m, y, &s, ON_PICTURE);
        }
        if self.light {
            return;
        }
        let mut words = Vec::new();
        if self.zoom != 0 {
            words.push(ZOOMS[self.zoom].1.to_string());
        }
        if self.ev != EV_ZERO {
            words.push(format!("{} EV", EVS[self.ev].1));
        }
        if !words.is_empty() {
            let foot = foot(&t.m) - t.m.margin_v - t.m.plate_h;
            plate_text(c, t, p.x + m, foot, &words.join("  "), ON_PICTURE);
        }
    }

    fn draw_scan(&self, ui: &mut Ui) {
        let t = *ui.theme();
        let a = ui.area();
        let c = ui.canvas();
        c.fill(a, PANEL_OFF);
        self.frame.draw(c, a);
        let words = match self.phase {
            Phase::Starting => "Starting\u{2026}",
            _ if self.frame.w == 0 => "Starting\u{2026}",
            _ => self.hint,
        };
        // Over the foot, in the middle: the code goes above it.
        let w = t.f.small_bold.measure(words) + 2 * t.m.plate_pad;
        let y = a.bottom() - t.m.plate_h - t.m.margin_v;
        plate_text(c, &t, a.x + (a.w - w) / 2, y, words, ON_PICTURE);
    }

    fn draw_gallery(&self, ui: &mut Ui) {
        ui.pictures(&self.tiles, |i| {
            let s = &self.shots[i];
            let thumb = match self.tiles_pic.get(&s.path) {
                Some(p) if p.w > 0 => Thumb::picture(p),
                Some(_) => Thumb::failed(),
                None => Thumb::waiting(),
            };
            if s.kind == Kind::Video {
                thumb.badge("video")
            } else {
                thumb
            }
        });
    }

    fn draw_full(&self, ui: &mut Ui) {
        let Some(s) = self.shots.get(self.tiles.at()) else {
            ui.viewer(&Viewer::new(&self.full_pic));
            return;
        };
        let mut lines = Vec::new();
        if self.info {
            lines = vec![media::date(s.when), files::size(s.bytes)];
            if let Some((w, h)) = self.full.size() {
                lines.push(format!("{w}\u{d7}{h}"));
            }
        }
        let mut v = Viewer::new(&self.full_pic)
            .place(&self.context)
            .details(&lines)
            .zoom(&self.full)
            .halves(Target::Command(PREV), Target::Command(NEXT));
        if s.kind == Kind::Video {
            let mark = match self.play.as_ref().map(|p| p.state) {
                Some(Playing::Playing) => None,
                Some(Playing::Paused) => Some("pause"),
                Some(Playing::Done) => Some("rotate-cw"),
                None => Some("play"),
            };
            if let Some(name) = mark {
                v = v.mark(name, Target::Command(PLAY));
            }
            if let Some(p) = &self.play {
                let bar = SeekBar {
                    pos_ms: p.drag_ms.unwrap_or(p.pos_ms),
                    dur_ms: p.dur_ms,
                    repeat: None,
                };
                v = v.seek(bar, SEEK);
            }
        }
        ui.viewer(&v);
    }
}

impl Page for Camera {
    fn title(&self) -> &str {
        match self.view {
            View::Finder => "Camera",
            View::Scan => "Scan QR code",
            _ => "Gallery",
        }
    }

    fn icon(&self) -> &str {
        "camera"
    }

    fn context(&self) -> Option<&str> {
        (self.view == View::Gallery).then_some(self.context.as_str())
    }

    fn status(&self) -> Option<(&str, Tone)> {
        self.rec.as_ref().map(|_| ("REC", Tone::Critical))
    }

    // The finder's keys make no sound: the shutter has its own, and in
    // video mode a key's blip would end up in the film.
    fn quiet(&self) -> bool {
        matches!(self.view, View::Finder | View::Scan)
    }

    /// Where the screen has room, under the gallery: the selected shot's
    /// date and size.
    fn detail(&self) -> Vec<(&str, String)> {
        match (self.view, self.shots.get(self.tiles.at())) {
            (View::Gallery, Some(s)) => vec![
                ("Date", media::date(s.when)),
                ("Size", files::size(s.bytes)),
            ],
            _ => Vec::new(),
        }
    }

    fn bars(&self) -> Bars {
        match self.view {
            View::Finder => {
                let rec = self.rec.is_some();
                let ready = self.phase == Phase::Live
                    && self.saving.len() < MAX_SAVING
                    && self.count.is_none();
                // Icons only: the buttons under the screen, the shutter in
                // the middle.
                let shutter = match (self.video, rec) {
                    (false, _) => Chip::new("aperture", "").main(),
                    (true, false) => Chip::new("record", "").main(),
                    (true, true) => Chip::new("square", "").danger(),
                };
                let shutter = shutter.runs(SHOOT).disabled(!ready && !rec);
                // 4, far left as on a phone: the gallery. Esc is Back.
                let gallery = Chip::new("images", "").runs(GALLERY).disabled(rec);
                if self.light {
                    Bars::actions()
                        .over()
                        .chip(4, gallery)
                        .chip(5, Chip::new("minus", "").runs(LESS))
                        .chip(6, shutter)
                        .chip(7, Chip::new("plus", "").runs(MORE))
                } else {
                    let mode = if self.video { "camera" } else { "video" };
                    Bars::actions()
                        .over()
                        .chip(4, gallery)
                        .chip(5, Chip::new(mode, "").runs(MODE).disabled(rec))
                        .chip(6, shutter)
                        .chip(7, Chip::new("sun", "").runs(LIGHT).on(self.ev != EV_ZERO))
                }
            }
            View::Scan => Bars::top_only(),
            View::Gallery => Bars::top().chip(6, Chip::new("trash-2", "Delete").hold()),
            View::Full if self.on_video() => {
                // 6 plays and pauses; 5 and 7 move once it has started.
                let main = match self.play.as_ref().map(|p| p.state) {
                    Some(Playing::Playing) => Chip::new("pause", ""),
                    Some(Playing::Done) => Chip::new("rotate-cw", ""),
                    _ => Chip::new("play", ""),
                };
                let idle = self.play.is_none();
                Bars::actions()
                    .over()
                    .chip(5, Chip::new("rewind", "").runs(BACK).disabled(idle))
                    .chip(6, main.main().runs(PLAY))
                    .chip(7, Chip::new("fast-forward", "").runs(AHEAD).disabled(idle))
            }
            View::Full => {
                let photo = self.full.size().is_some();
                let b = Bars::actions()
                    .over()
                    .chip(6, Chip::new("trash-2", "Delete").hold());
                if photo {
                    b.chip(
                        5,
                        Chip::new("zoom-out", "")
                            .runs(ZOOM_OUT)
                            .disabled(!self.full.can_zoom_out()),
                    )
                    .chip(
                        7,
                        Chip::new("zoom-in", "")
                            .runs(ZOOM_IN)
                            .disabled(!self.full.can_zoom_in()),
                    )
                } else {
                    b
                }
            }
        }
    }

    fn frame_ms(&self) -> u64 {
        40
    }

    fn start(&mut self, cx: &mut Cx) {
        self.m = cx.theme().m;
        self.full = PictureView::new(self.m.width, self.m.height);
        // Framing a shot takes as long as it takes: the screen stays on
        // while the camera is in front. Home, a lock or the power key end it.
        cx.keep_awake(true);
        self.load(cx);
        self.refresh();
        self.launch(cx);
        self.want_last_thumb();
    }

    fn stop(&mut self, cx: &mut Cx) {
        self.quitting = true;
        self.cancel_count(cx);
        self.cancel_wait(cx);
        // Quit finishes a recording before the helper exits.
        self.send(Cmd::Quit);
    }

    fn front(&mut self, front: bool, cx: &mut Cx) {
        if front {
            cx.keep_awake(true);
            if matches!(self.view, View::Finder | View::Scan) {
                self.restart();
            }
            if self.view == View::Scan {
                self.scan_awake(cx);
            }
            cx.redraw();
            return;
        }
        self.cancel_count(cx);
        self.cancel_wait(cx);
        // The app is stopped right after this, so it can't wait for
        // `recdone`: the helper finishes the file on its own.
        if self.rec.take().is_some() {
            self.send(Cmd::RecStop);
        }
        // `stop` below ends playing too; the picture stays, paused.
        self.play = None;
        cx.keep_awake(false);
        self.send(Cmd::Stop);
    }

    fn ready(&mut self, _: Watch, cx: &mut Cx) {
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
        cx.redraw();
    }

    fn exited(&mut self, _: i32, code: Option<i32>, cx: &mut Cx) {
        if code != Some(0) {
            eprintln!("gh0st-camera: the helper exited: {code:?}");
        }
        self.gone(cx);
        cx.redraw();
    }

    fn timer(&mut self, t: Timer, cx: &mut Cx) {
        if self.scan_awake == Some(t) {
            self.scan_awake = None;
            cx.keep_awake(false);
            return;
        }
        if self.rec_wait == Some(t) {
            self.rec_wait = None;
            // Only if the finder still films, live.
            if self.view == View::Finder
                && self.video
                && self.phase == Phase::Live
                && self.helper.is_some()
            {
                self.start_rec();
            }
            cx.redraw();
            return;
        }
        let Some((n, t)) = &mut self.count else {
            return;
        };
        *n -= 1;
        if *n == 0 {
            let t = *t;
            cx.cancel(t);
            self.count = None;
            self.take(cx);
        } else {
            self.sound(Sound::Count, cx);
        }
    }

    fn can_back(&self) -> bool {
        self.view != View::Finder
    }

    fn back(&mut self, cx: &mut Cx) -> bool {
        match self.view {
            View::Full => {
                self.stop_play();
                self.view = View::Gallery;
                self.info = false;
                self.full_pic = Picture::default();
                self.asks.retain(|a| a.what != For::Full);
                self.want_tiles();
                false
            }
            View::Gallery => {
                self.close_review();
                false
            }
            View::Scan => {
                self.close_scan(cx);
                false
            }
            View::Finder => {
                if self.light {
                    self.light = false;
                    return false;
                }
                !self.cancel_count(cx)
            }
        }
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        let review = matches!(self.view, View::Gallery | View::Full);
        if key == Key::Soft(6) && review && !self.on_video() {
            self.delete(cx);
        }
    }

    fn answer(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        if id == ASK_LINK
            && let Some(url) = self.link.take()
        {
            if matches!(answer, Answer::Yes(_)) {
                cx.open_uri(&url);
            }
            self.used = Some(url);
            self.scan_awake(cx);
            cx.keep_awake(true);
            self.restart();
        }
    }

    /// The light's slider follows a drag, and the helper hears each new
    /// stop. The seek bar follows one too, and the helper seeks once, on
    /// the release: one seek a drag, not one a mouse report.
    fn pointer(&mut self, e: &Pointer, _: &mut Cx) -> bool {
        let held = matches!(e.kind, PointerKind::Press | PointerKind::Move);
        // A drag whose release went elsewhere, under the menu, ends here.
        if let Some(p) = self.play.as_mut().filter(|_| e.kind == PointerKind::Press) {
            p.drag_ms = None;
        }
        match (e.kind, e.target) {
            (_, Some(Target::Raw(EV_SLIDER))) if held => {
                let mut ev = self.ev_slider();
                let moved = ev.point(e);
                if moved {
                    self.set_ev(ev.at());
                }
                e.kind == PointerKind::Press || moved
            }
            (_, Some(Target::Raw(SEEK))) if held => {
                let Some(p) = self.play.as_mut().filter(|p| p.dur_ms > 0) else {
                    return false;
                };
                p.drag_ms = Some((p.dur_ms as f32 * e.fraction()) as u64);
                true
            }
            // The release lands wherever the pointer is: it ends the drag
            // on or off the bar.
            (PointerKind::Release, _) => match self.play.as_mut().and_then(|p| p.drag_ms.take()) {
                Some(at) => {
                    self.seek_to(at);
                    true
                }
                None => false,
            },
            // The mouse went mid-drag: the bar goes back, with no seek.
            (PointerKind::Cancel, _) => self
                .play
                .as_mut()
                .is_some_and(|p| p.drag_ms.take().is_some()),
            _ => false,
        }
    }

    fn commands(&self, c: &mut Commands) {
        let rec = self.rec.is_some();
        let live = self.phase == Phase::Live;
        if self.view == View::Scan {
            return;
        }
        if self.view == View::Gallery {
            c.arrows([PREV, NEXT, UP, DOWN], ["Left", "Right", "Up", "Down"]);
            c.add(Command::action(FULL, "Open").keys("Enter").keys_only());
            return;
        }
        if self.on_video() {
            let (l, r) = if self.play.is_some() {
                ("Back 5 s", "Ahead 5 s")
            } else {
                ("Newer", "Older")
            };
            c.add(Command::action(PREV, l).keys("z").keys_only().repeats());
            c.add(Command::action(NEXT, r).keys("c").keys_only().repeats());
            let play = match self.play.as_ref().map(|p| p.state) {
                Some(Playing::Playing) => "Pause",
                Some(Playing::Done) => "Play again",
                _ => "Play",
            };
            c.add(Command::action(PLAY, play).keys("Enter"));
            c.add(Command::action(BACK, "Back 5 s").keys_only());
            c.add(Command::action(AHEAD, "Ahead 5 s").keys_only());
            c.add(Command::action(INFO, "Details"));
            c.add(Command::action(DELETE, "Delete"));
            return;
        }
        if self.view == View::Full {
            if self.full.zoomed() {
                c.arrows(
                    [PREV, NEXT, UP, DOWN],
                    ["Look left", "Look right", "Look up", "Look down"],
                );
            } else {
                c.add(
                    Command::action(PREV, "Newer")
                        .keys("z")
                        .keys_only()
                        .repeats(),
                );
                c.add(
                    Command::action(NEXT, "Older")
                        .keys("c")
                        .keys_only()
                        .repeats(),
                );
            }
            c.add(Command::action(ZOOM_OUT, "Zoom out").keys_only());
            c.add(Command::action(ZOOM_IN, "Zoom in").keys_only());
            c.add(Command::action(INFO, "Details").keys("Enter").keys_only());
            return;
        }
        c.group("Shoot");
        let shoot = match (self.video, rec) {
            (false, _) => "Take a photo",
            (true, false) => "Record",
            (true, true) => "Stop recording",
        };
        c.add(
            Command::action(SHOOT, shoot)
                .keys("Enter Space")
                .keys_only()
                .enabled(live),
        );
        c.add(
            Command::choice(MODE, "Mode", MODES[self.video as usize])
                .options(MODES)
                .keys("Tab")
                .enabled(!rec),
        );
        c.add(
            Command::choice(ZOOM, "Zoom", ZOOMS[self.zoom].1)
                .options(ZOOMS.map(|z| z.1))
                .keys("z c"),
        );
        c.add(
            Command::choice(EV, "Light", EVS[self.ev].1)
                .options(EVS.map(|e| e.1))
                .keys("x f"),
        );
        if self.light {
            c.add(Command::action(LESS, "Less light").keys_only());
            c.add(Command::action(MORE, "More light").keys_only());
        } else {
            c.add(Command::action(LIGHT, "Light").keys_only());
        }
        c.add(
            Command::action(GALLERY, "Gallery")
                .keys("p")
                .opens()
                .enabled(!rec),
        );
        c.add(
            Command::action(SCAN, "Scan QR code")
                .keys("q")
                .opens()
                .enabled(!rec),
        );
        c.group("Photo");
        c.add(
            Command::choice(TIMER, "Timer", TIMER_WORDS[self.timer])
                .options(TIMER_WORDS)
                .keys("t"),
        );
        c.add(Command::toggle(GRID, "Grid", self.grid).keys("g"));
        c.add(
            Command::choice(LOOK, "Look", LOOKS[self.look].1)
                .options(LOOKS.map(|l| l.1))
                .keys("l")
                .enabled(!self.video),
        );
        c.add(
            Command::choice(QUALITY, "Quality", QUALITIES[self.quality].1)
                .options(QUALITIES.map(|q| q.1)),
        );
        if RAW_BUILT {
            c.add(Command::toggle(RAW, "Keep RAW (DNG)", self.raw));
        }
        c.group("Video");
        c.add(
            Command::choice(VIDEO, "Size", SIZES[self.size_at()].1)
                .options(SIZES.map(|s| s.1))
                .enabled(!rec),
        );
        c.add(Command::toggle(MIC, "Sound", self.mic).enabled(!rec));
        let mut mic = Command::choice(MIC_SOURCE, "Microphone", self.mic_label());
        if let Some(all) = self.mic_options() {
            mic = mic.options(all);
        }
        c.add(mic.enabled(self.mic && !rec));
        c.group("Camera");
        c.add(Command::choice(FLICKER, "Mains", MAINS[self.flicker60 as usize]).options(MAINS));
        c.add(Command::toggle(SOUNDS, "Shutter sound", self.sounds));
    }

    fn command(&mut self, id: u32, step: Step, cx: &mut Cx) {
        let fwd = !matches!(step, Step::Prev);
        // Where the step takes a choice of `n` values from `i`: a pick goes
        // straight there, the arrows stop at the ends or go round.
        let to = |i: usize, n: usize, round: bool| match step {
            Step::Nth(k) => k.min(n - 1),
            Step::Prev if round => (i + n - 1) % n,
            Step::Prev => i.saturating_sub(1),
            _ if round => (i + 1) % n,
            _ => (i + 1).min(n - 1),
        };
        match id {
            SHOOT => self.shoot(cx),
            MODE => {
                let video = to(self.video as usize, MODES.len(), true) == 1;
                if video != self.video {
                    self.cancel_count(cx);
                    self.cancel_wait(cx);
                    self.video = video;
                    self.frame = Picture::default();
                    self.send(Cmd::Stop);
                    self.restart();
                }
            }
            ZOOM => {
                self.zoom = to(self.zoom, ZOOMS.len(), false);
                self.send(Cmd::Set("zoom".into(), ZOOMS[self.zoom].0.to_string()));
            }
            EV | LESS | MORE => {
                let at = match (id, step) {
                    (EV, Step::Nth(k)) => k.min(EVS.len() - 1),
                    _ => {
                        let up = match id {
                            LESS => false,
                            MORE => true,
                            _ => fwd,
                        };
                        let mut ev = self.ev_slider();
                        ev.step(up);
                        ev.at()
                    }
                };
                // The arrows show the control too, so you see what moved.
                self.light = true;
                self.set_ev(at);
            }
            LIGHT => self.light = true,
            GALLERY => self.open_review(cx),
            SCAN => self.open_scan(cx),
            // Left goes forward too, as its one key does.
            TIMER => {
                self.timer = match step {
                    Step::Nth(k) => k.min(TIMERS.len() - 1),
                    _ => (self.timer + 1) % TIMERS.len(),
                };
            }
            LOOK => {
                self.look = to(self.look, LOOKS.len(), true);
                self.send(Cmd::Set("look".into(), LOOKS[self.look].0.into()));
            }
            GRID => self.grid = !self.grid,
            QUALITY => {
                self.quality = to(self.quality, QUALITIES.len(), true);
                self.send(Cmd::Set(
                    "quality".into(),
                    QUALITIES[self.quality].0.to_string(),
                ));
            }
            RAW => self.raw = !self.raw,
            VIDEO => {
                let size = SIZES[to(self.size_at(), SIZES.len(), true)].0;
                if size != self.size {
                    self.cancel_wait(cx);
                    self.size = size;
                    if self.video {
                        self.send(Cmd::Stop);
                        self.restart();
                    }
                }
            }
            MIC => self.mic = !self.mic,
            SOUNDS => self.sounds = !self.sounds,
            MIC_SOURCE if self.mics.is_none() => {
                self.mic_step = Some(step);
                self.send(Cmd::Mics);
                return;
            }
            MIC_SOURCE => self.step_mic(step),
            PLAY => self.play_pause(),
            BACK => self.seek(false),
            AHEAD => self.seek(true),
            PREV | NEXT if self.play.is_some() => self.seek(id == NEXT),
            DELETE => self.delete(cx),
            FLICKER => {
                self.flicker60 = to(self.flicker60 as usize, MAINS.len(), true) == 1;
                let hz = if self.flicker60 { "60" } else { "50" };
                self.send(Cmd::Set("flicker".into(), hz.into()));
            }
            PREV | NEXT | UP | DOWN if self.view == View::Gallery => {
                let (dx, dy) = match id {
                    PREV => (-1, 0),
                    NEXT => (1, 0),
                    UP => (0, -1),
                    _ => (0, 1),
                };
                if self.tiles.step(dx, dy) {
                    self.want_tiles();
                }
            }
            PREV | NEXT | UP | DOWN if self.full.zoomed() => {
                // A third of the view at a time.
                let (dx, dy) = match id {
                    PREV => (-1, 0),
                    NEXT => (1, 0),
                    UP => (0, -1),
                    _ => (0, 1),
                };
                if self.full.pan(dx, dy) {
                    self.want_full();
                }
            }
            PREV => self.step(-1),
            NEXT => self.step(1),
            FULL => self.open_full(),
            ZOOM_IN | ZOOM_OUT => {
                let moved = if id == ZOOM_IN {
                    self.full.zoom_in()
                } else {
                    self.full.zoom_out()
                };
                if moved {
                    self.want_full();
                }
            }
            INFO => self.info = !self.info,
            _ => {}
        }
        if !matches!(
            id,
            SHOOT
                | ZOOM
                | EV
                | LESS
                | MORE
                | LIGHT
                | GALLERY
                | SCAN
                | PREV
                | NEXT
                | UP
                | DOWN
                | FULL
                | ZOOM_IN
                | ZOOM_OUT
                | INFO
                | PLAY
                | BACK
                | AHEAD
                | DELETE
        ) {
            self.save(cx);
        }
    }

    fn draw(&self, ui: &mut Ui) {
        if let Phase::Failed(why) = self.phase
            && matches!(self.view, View::Finder | View::Scan)
        {
            ui.message("camera", why);
            return;
        }
        match self.view {
            View::Finder => self.draw_finder(ui),
            View::Scan => self.draw_scan(ui),
            View::Gallery => self.draw_gallery(ui),
            View::Full => self.draw_full(ui),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_4_3_screen_keeps_its_rails_and_video_stays_on_screen() {
        use gh0st_ui::theme::CARDPUTER;
        assert_eq!(preview_size(&CARDPUTER, false), (226, 170));
        assert_eq!(preview_size(&CARDPUTER, true), (302, 170));
        let m = Metrics::for_display(320, 240);
        assert_eq!(rail_w(&m), CARDPUTER.rail_w);
        assert_eq!(preview_size(&m, false), (226, 170));
        assert_eq!(preview_size(&m, true), (320, 180));
        assert_eq!(rail_w(&Metrics::for_display(480, 270)), 60);
    }

    #[test]
    fn the_menu_offers_only_what_the_helper_does() {
        let cam = Camera::with(Source::Fake { camera: true }, std::env::temp_dir());
        let mut c = Commands::new();
        cam.commands(&mut c);
        let ids: Vec<u32> = c.iter().map(Command::id).collect();
        assert_eq!(ids.contains(&RAW), RAW_BUILT);
        assert!(ids.contains(&MIC) && ids.contains(&MIC_SOURCE));
        assert!(cam.mic, "video has sound unless turned off");
        assert_eq!(cam.mic_label(), "Auto");
    }

    #[test]
    fn every_look_name_fits_the_rail() {
        let t = Theme::default();
        for (id, name) in LOOKS {
            let w = t.f.small_bold.measure(name);
            assert!(w <= rail_w(&t.m), "{id}: {name} is {w} px");
        }
    }

    #[test]
    fn every_look_is_one_the_helper_makes() {
        let helper = include_str!("../camd/look.cpp");
        for (id, _) in LOOKS.iter().skip(1) {
            assert!(helper.contains(&format!("r.id = \"{id}\";")), "{id}");
        }
        assert_eq!(helper.matches("r.id = ").count(), LOOKS.len() - 1);
        assert_eq!(look_of(Some("velvet")), 0);
        assert_eq!(look_of(None), 0);
        assert_eq!(LOOKS[look_of(Some("mono"))].1, "Mono");
    }

    #[test]
    fn the_microphone_steps_from_auto_through_each_and_back() {
        let mut cam = Camera::with(Source::Fake { camera: true }, std::env::temp_dir());
        cam.mics = Some(vec![
            ("alsa_input.platform-sound".into(), "Built-in Audio".into()),
            ("alsa_input.usb-Mic.mono".into(), "USB Mic".into()),
        ]);
        cam.step_mic(Step::Next);
        assert_eq!(cam.mic_label(), "Built-in Audio");
        cam.step_mic(Step::Next);
        assert_eq!(cam.mic_label(), "USB Mic");
        cam.step_mic(Step::Next);
        assert_eq!(cam.mic_label(), "Auto");
        cam.step_mic(Step::Prev);
        assert_eq!(cam.mic_source, "alsa_input.usb-Mic.mono");
        // Unplugged: still named, by its source.
        cam.mics = Some(vec![]);
        assert_eq!(cam.mic_label(), "usb-Mic");
    }
}
