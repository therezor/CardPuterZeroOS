//! The notice, the welcome and the training: the keyboard, then the design
//! system, tried on the real chips, rows, menu and help, with a joke a
//! lesson. Each passes on the keys it asks for. The last screen hands out
//! the reward, the Phantom palette.

use super::Shared;
use gh0st_app::prelude::*;
use gh0st_core::i18n::tr;
use gh0st_ui::Rect;
use gh0st_ui::font::Font;
use gh0st_ui::widgets;

/// Shown first while builds are a test release. False drops the screen.
pub const PRERELEASE: bool = false;

/// The training's screens: eight lessons, then the reward.
pub const LESSONS: usize = 9;
const TITLES: [&str; LESSONS] = [
    "Typing",
    "Caps lock",
    "Moving",
    "Symbols",
    "The bars",
    "Rows",
    "Menu and help",
    "Taking care",
    "Graduation",
];
/// The moving lesson's board, where the dot starts, and the ring.
const BOARD: (i32, i32) = (5, 4);
const START: (i32, i32) = (1, 1);
const RING: (i32, i32) = (3, 2);
/// The fewest moves from the start to the ring: a sober walk.
const SOBER: u32 = 3;
const PARANOIA: [&str; 3] = ["Low", "Healthy", "Max"];
/// The rows lesson's rows: the hat, the paranoia and the secrets.
const ROWS: usize = 3;
/// How long the pass line shows before the next lesson.
const PASS_MS: u64 = 1100;
/// Config keys: training done unlocks Phantom; the palette to wear it.
const TOUR_DONE: &str = "gh0st.tour_done";
const PALETTE: &str = gh0st_core::config::key::PALETTE;

const NEXT_LESSON: u32 = 901;
const SKIP_TOUR: u32 = 902;
const BOOM: u32 = 903;

/// Before anything: what this build is.
pub struct Notice;

impl Page for Notice {
    fn title(&self) -> &str {
        gh0st_core::i18n::tr("Before you start")
    }

    fn icon(&self) -> &str {
        "triangle-alert"
    }

    fn context(&self) -> Option<&str> {
        Some("")
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if key == Key::Enter {
            cx.done();
        }
    }

    /// There is nothing before it.
    fn back(&mut self, _: &mut Cx) -> bool {
        false
    }

    fn draw(&self, ui: &mut Ui) {
        ui.notice(
            "triangle-alert",
            Some(Tone::Warning),
            "A beta test build",
            "It can still break,\nand the SDK may change.",
            &[("Enter", "go on")],
        );
    }
}

pub struct Welcome {
    a: Shared,
}

impl Welcome {
    pub fn new(a: Shared) -> Welcome {
        Welcome { a }
    }
}

impl Page for Welcome {
    fn title(&self) -> &str {
        gh0st_core::i18n::tr("Welcome")
    }

    fn context(&self) -> Option<&str> {
        Some("")
    }

    fn bars(&self) -> Bars {
        Bars::top().chip(6, Chip::new("skip-forward", "Skip"))
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        let tour = match key {
            Key::Enter => true,
            Key::Soft(6) => false,
            _ => return,
        };
        self.a.borrow_mut().tour = tour;
        cx.done();
    }

    /// Back to the notice, if there is one.
    fn back(&mut self, _: &mut Cx) -> bool {
        PRERELEASE
    }

    fn draw(&self, ui: &mut Ui) {
        ui.notice(
            widgets::LOGO,
            Some(Tone::Info),
            "Welcome to Gh0st OS",
            "We know nothing about you.\nLet's keep it that way.",
            &[("Enter", "take the training")],
        );
    }
}

pub struct Lesson {
    n: usize,
    label: String,
    a: Shared,
    passed: bool,
    /// The typing lessons: what is typed so far.
    typed: String,
    /// Moving: the dot, and how many moves it took.
    dot: (i32, i32),
    moves: u32,
    /// Rows: the selection, the hat and the paranoia.
    rows: List,
    hat: bool,
    paranoia: usize,
}

impl Lesson {
    pub fn new(n: usize, label: &str, a: Shared) -> Lesson {
        // Paranoia first: the choice is what the lesson is about.
        let mut rows = List::stopping();
        rows.set_len(ROWS);
        rows.select(1);
        Lesson {
            n,
            label: label.into(),
            a,
            passed: false,
            typed: String::new(),
            dot: START,
            moves: 0,
            rows,
            hat: false,
            paranoia: 1,
        }
    }

    /// The text a typing lesson asks for.
    fn word(&self) -> Option<&'static str> {
        match self.n {
            0 => Some("opsec"),
            1 => Some("OPSEC"),
            3 => Some(FAKE_EMAIL),
            _ => None,
        }
    }

    /// The key of this lesson's Skip chip, or the reward's Later.
    fn skip_key(&self) -> u8 {
        match self.n {
            4 | 7 => 5,
            _ => 6,
        }
    }

    /// Says so, then the next lesson after a beat.
    fn pass(&mut self, said: &str, cx: &mut Cx) {
        if !self.passed {
            self.passed = true;
            cx.toast_tone(Tone::Ok, tr(said));
            cx.after(PASS_MS);
        }
    }

    fn type_key(&mut self, key: Key, cx: &mut Cx) {
        let Some(word) = self.word() else {
            return;
        };
        match key {
            Key::Tab => cx.done(),
            Key::Backspace => {
                self.typed.pop();
            }
            Key::Char(c) if word[self.typed.len()..].starts_with(c) => {
                self.typed.push(c);
                if self.typed == word {
                    let said = match self.n {
                        0 => "Sworn in. We believe you. Mostly.",
                        1 => "The neighbours heard. Fine.",
                        _ => "Perfect. We'll never write.",
                    };
                    self.pass(said, cx);
                }
            }
            Key::Char(_) => cx.toast("Typo. The van outside saw that."),
            _ => {}
        }
    }

    fn move_key(&mut self, key: Key, cx: &mut Cx) {
        let (x, y) = self.dot;
        let to = match key {
            Key::Up => (x, (y - 1).max(0)),
            Key::Down => (x, (y + 1).min(BOARD.1 - 1)),
            Key::Left => ((x - 1).max(0), y),
            Key::Right => ((x + 1).min(BOARD.0 - 1), y),
            Key::Enter if self.dot == RING => {
                let said = if self.moves <= SOBER {
                    "Sober. Suspiciously sober."
                } else {
                    "Zigzag. We'll call it evasive driving."
                };
                return self.pass(said, cx);
            }
            _ => return,
        };
        self.moves += 1;
        self.dot = to;
    }

    fn row_key(&mut self, key: Key, cx: &mut Cx) {
        let n = PARANOIA.len() as i32;
        let step = |p: usize, d: i32| (p as i32 + d).clamp(0, n - 1) as usize;
        let on_choice = self.rows.selected() == 1;
        match (self.rows.key(key), key) {
            (Some(Action::Open(0)), _) => self.hat = !self.hat,
            (Some(Action::Open(2)), _) => cx.toast("Nice try."),
            (Some(Action::Open(1)), _) => self.paranoia = step(self.paranoia, 1),
            (Some(Action::Change(1, d)), _) => self.paranoia = step(self.paranoia, d),
            (_, Key::Soft(7)) if on_choice => self.paranoia = step(self.paranoia, 1),
            (_, Key::Soft(5)) if on_choice => self.paranoia = step(self.paranoia, -1),
            _ => {}
        }
        if self.hat && self.paranoia == PARANOIA.len() - 1 {
            self.pass("Fashionable and unreadable.", cx);
        }
    }
}

impl Page for Lesson {
    fn title(&self) -> &str {
        tr(TITLES[self.n])
    }

    fn icon(&self) -> &str {
        if self.n == 8 { "" } else { "keyboard" }
    }

    fn context(&self) -> Option<&str> {
        Some(&self.label)
    }

    fn typing(&self) -> bool {
        self.word().is_some()
    }

    fn bars(&self) -> Bars {
        let skip = Chip::new("skip-forward", "Skip");
        let bars = Bars::top();
        match self.n {
            0 | 1 | 3 => bars.hints([("Esc", "back"), ("Tab", "skip")]),
            4 => bars
                .chip(5, skip)
                .chip(7, Chip::new("triangle-alert", "Don't")),
            5 if self.rows.selected() == 1 => bars
                .chip(5, Chip::new("chevron-left", "Prev"))
                .chip(6, skip)
                .chip(7, Chip::new("chevron-right", "Next")),
            7 => bars
                .chip(5, skip)
                .chip(7, Chip::new("", "Boom").danger().hold().runs(BOOM)),
            8 => bars.chip(6, Chip::new("clock", "Later")),
            _ => bars.chip(6, skip),
        }
    }

    /// The reward screen marks the training done: Phantom is earned.
    fn start(&mut self, cx: &mut Cx) {
        if self.n == 8 {
            cx.settings().set_bool(TOUR_DONE, true);
        }
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if self.passed {
            return;
        }
        if key == Key::Soft(self.skip_key()) {
            return cx.done();
        }
        match self.n {
            0 | 1 | 3 => self.type_key(key, cx),
            2 => self.move_key(key, cx),
            4 if key == Key::Soft(7) => self.pass("You pressed it. Of course you did.", cx),
            5 => self.row_key(key, cx),
            8 if key == Key::Enter => {
                cx.settings().set_str(PALETTE, "Phantom");
                cx.done();
            }
            _ => {}
        }
    }

    fn timer(&mut self, _: Timer, cx: &mut Cx) {
        cx.done();
    }

    fn commands(&self, c: &mut Commands) {
        c.group("Setup");
        if self.n == 6 {
            c.add(Command::action(NEXT_LESSON, "Next lesson"));
        }
        if self.n < 8 {
            c.add(Command::action(SKIP_TOUR, "Skip training"));
        }
    }

    fn command(&mut self, id: u32, _: gh0st_app::Step, cx: &mut Cx) {
        match id {
            NEXT_LESSON => self.pass("It was never secret. Act surprised.", cx),
            BOOM => self.pass("Boom. Nothing happened. Breathe.", cx),
            SKIP_TOUR => {
                self.a.borrow_mut().tour = false;
                cx.done();
            }
            _ => {}
        }
    }

    fn draw(&self, ui: &mut Ui) {
        if self.n == 8 {
            return ui.notice(
                widgets::LOGO,
                Some(Tone::Ok),
                "Training complete",
                "You were never here.\nUnlocked: Phantom, a palette for ghosts.",
                // Later is the chip on 6; a pill would say it twice.
                &[("Enter", "wear it")],
            );
        }
        let t = *ui.theme();
        let typed = self.typed.chars().count();
        match self.n {
            0 => typing(ui, "opsec", typed, SWEAR),
            1 => typing(ui, "OPSEC", typed, MEAN_IT),
            2 => moving(ui, self.dot),
            3 => typing(ui, FAKE_EMAIL, typed, EMAIL),
            4 => bars(ui),
            5 => rows(ui, &self.rows, self.hat, self.paranoia),
            6 => para(ui, MENU, t.f.body, t.m.lesson.text_h),
            _ => para(ui, BOOM_TEXT, t.f.small, t.m.lesson.small_h),
        }
    }
}

const SWEAR: &str = "Raise your right hand. Promise you won't hack anything. Type opsec to swear.";
const MEAN_IT: &str = "Now say it like you mean it. Press Shift twice for caps lock.";
const SOBRIETY: &str = "Field sobriety test. Walk the dot to the ring. Straight line, agent.";
/// No domain ending, so it can never be someone's address.
const FAKE_EMAIL: &str = "no@pe";
const EMAIL: &str =
    "Give us your email. Kidding. Type a fake one. Sym, then a key, types its symbol.";
const DONT: &str = "A word over a number key says what it does. See 7? It says Don't. So don't.";
const HAT: &str = "Put on your tinfoil hat. Turn paranoia up.";
const MENU: &str = "Secret menu on 8. Find Next lesson. Tell no one. Fn and H list every key.";
const BOOM_TEXT: &str = "Hold 7 to self-destruct. Relax, it's a drill. Anything that erases wants a hold, never Enter. Leaving an app is a hold too: Esc. Fn and Tab switch apps.";

/// Wrapped text in the soft ink, its lines `h` apart.
fn para(ui: &mut Ui, s: &str, f: Font, h: i32) {
    let ink = widgets::soft(ui.theme());
    ui.styled(tr(s), f, h, ink);
}

/// The note, then the word to type, the typed part lit, a caret after it.
fn typing(ui: &mut Ui, word: &str, typed: usize, note: &str) {
    let t = *ui.theme();
    let l = t.m.lesson;
    para(ui, note, t.f.small, l.small_h);
    ui.space(l.word_gap);
    let f = t.f.big;
    let r = ui.take(f.cap());
    let c = ui.canvas();
    let mut x = r.x + (r.w - f.measure(word)) / 2;
    let base = r.y + f.cap();
    for (i, ch) in word.chars().enumerate() {
        let col = if i < typed { t.c.accent } else { t.c.border };
        x = f.draw(c, x, base, &ch.to_string(), col);
        if i + 1 == typed {
            let h = l.caret_above + f.cap() + l.caret_below;
            widgets::caret(c, &t, x + t.m.caret_gap, r.y - l.caret_above, h, true);
        }
    }
}

/// The joke, then the board with the dot and the ring, and the keys.
fn moving(ui: &mut Ui, dot: (i32, i32)) {
    let t = *ui.theme();
    let l = t.m.lesson;
    para(ui, SOBRIETY, t.f.small, l.small_h);
    ui.space(l.board_gap);
    let cell = l.cell;
    let r = ui.take(cell * BOARD.1);
    let board = Rect::new(r.x + t.m.margin + l.board_in, r.y, cell * BOARD.0, r.h);
    let c = ui.canvas();
    for gy in 0..BOARD.1 {
        for gx in 0..BOARD.0 {
            let cr = Rect::new(
                board.x + gx * cell + l.cell_pad,
                board.y + gy * cell + l.cell_pad,
                cell - 2 * l.cell_pad,
                cell - 2 * l.cell_pad,
            );
            c.round_rect(cr, l.cell_r, t.c.surface);
        }
    }
    let centre = |(gx, gy): (i32, i32)| {
        (
            (board.x + gx * cell + cell / 2) as f32,
            (board.y + gy * cell + cell / 2) as f32,
        )
    };
    let (tx, ty) = centre(RING);
    c.circle(tx, ty, l.ring_r as f32, t.c.accent);
    c.circle(tx, ty, l.dot_r as f32, t.c.surface);
    let (dx, dy) = centre(dot);
    c.circle(dx, dy, l.dot_r as f32, t.c.fg);
    let x = board.right() + l.legend_gap;
    let w = r.right() - t.m.margin - x;
    let h = t.m.keys_line_h;
    for (i, (keys, what)) in [("f", "up"), ("x", "down"), ("z", "left"), ("c", "right")]
        .iter()
        .enumerate()
    {
        let kr = Rect::new(x, board.y + i as i32 * h, w, h);
        widgets::keys_line(c, &t, kr, keys, l.legend_key_w, tr(what), "");
    }
}

/// Callouts up to the top bar's two ends, then the joke.
fn bars(ui: &mut Ui) {
    let t = *ui.theme();
    let l = t.m.lesson;
    let (x, w) = ui.column();
    let area = ui.area();
    let r = ui.take(l.callout_h);
    let c = ui.canvas();
    let ink = t.c.accent;
    let left = area.x + t.m.margin + l.callout_in;
    let right = area.right() - t.m.margin - l.callout_end;
    for at in [left, right] {
        c.fill(Rect::new(at, area.y, 1, l.callout_len), ink);
    }
    let y = r.y + l.callout_label_y;
    let lr = Rect::new(x, y, w / 2, l.callout_label_h);
    widgets::text_in(c, t.f.small, lr, gh0st_core::i18n::tr("where you are"), ink);
    let rr = Rect::new(x + w / 2, y, w - w / 2, l.callout_label_h);
    widgets::text_right(
        c,
        t.f.small,
        rr.right(),
        rr,
        gh0st_core::i18n::tr("clock, battery, network"),
        ink,
    );
    para(ui, DONT, t.f.body, l.text_h);
}

/// Three rows whose right sides differ: a switch, a choice, a page.
fn rows(ui: &mut Ui, list: &List, hat: bool, paranoia: usize) {
    let t = *ui.theme();
    para(ui, HAT, t.f.small, t.m.lesson.small_h);
    ui.space(t.m.lesson.rows_gap);
    ui.list(
        list,
        &[
            Row::toggle(gh0st_core::i18n::tr("Tinfoil hat"), hat).icon("shield"),
            Row::choice(tr("Paranoia"), tr(PARANOIA[paranoia])).icon("eye"),
            Row::link(gh0st_core::i18n::tr("Secrets")).icon("lock"),
        ],
    );
}
