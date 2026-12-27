//! The home screen: every app as a grid of tiles, a list of rows, or one
//! row of cards as stock's slider, the user's pick (`gh0st.home_layout`).
//! What isn't pinned keeps the default order, or sorts by name or newest
//! install first (`gh0st.home_sort`).
//! Nav mode moves and opens. Search mode, entered with S, filters as you
//! type.
//!
//! Folders are home's alone: an app's folder (Settings > Apps, or home's
//! menu) groups it under one tile, which opens to its apps. An app opens
//! the same from a folder as from home. Search on home finds every app wherever it sits;
//! in a folder, only its apps.
//!
//! Motion is short (`gh0st.animations` turns it off): the selection frame
//! glides to the new item, a page change scrolls the grid up or down or the
//! list, the row slides its cards one place, and a folder's apps slide in
//! from the right as it opens, home's from the left as it closes. Each runs a fixed time with
//! an ease-out, and the shell draws frames only while one runs.

use crate::motion::{self, lerp, lerp_rect};
use gh0st_core::keys::Key;
use gh0st_core::line::{LineEdit, Outcome};
use gh0st_core::search::score;
use gh0st_ui::Canvas;
use gh0st_ui::geom::Rect;
use gh0st_ui::icon::{self, IconSize};
use gh0st_ui::image::Image;
use gh0st_ui::marquee::Marquee;
use gh0st_ui::theme::Theme;
use gh0st_ui::widgets::{self, AppItem, Status, Visual};
use std::cell::{OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

pub use gh0st_core::apps::{Layout, Sort};

/// A row of home's menu.
pub struct MenuRow<'a> {
    pub label: &'a str,
    /// A choice shows `‹ value ›`.
    pub choice: Option<&'a str>,
    /// A count in a tag: how many notifications.
    pub count: Option<&'a str>,
    pub keys: &'a str,
    /// Can't be used now: Pin with nothing selected, Folder on a folder.
    pub dim: bool,
}

impl MenuRow<'_> {
    fn row(&self, t: &Theme) -> widgets::Row<'_> {
        widgets::Row {
            icon: None,
            tint: t.c.accent,
            label: self.label,
            trailing: match (self.choice, self.count) {
                (Some(v), _) => widgets::Trailing::Choice(v),
                (None, Some(n)) => widgets::Trailing::Tag(n, gh0st_ui::theme::Tone::Info),
                (None, None) => widgets::Trailing::None,
            },
        }
    }
}

/// Where home's menu lies: each shown row's index and rect, and the keys
/// column's width.
pub struct MenuPlace {
    pub rows: Vec<(usize, Rect)>,
    keys_w: i32,
    /// The first row shown, how many fit, and how many there are.
    top: usize,
    fit: usize,
    total: usize,
}

impl MenuPlace {
    /// The row under `(x, y)`, by its index in the menu.
    pub fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        self.rows
            .iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|&(i, _)| i)
    }
}

/// How many of home's menu rows fit the body: six on the panel.
pub fn menu_fit(t: &Theme) -> usize {
    (widgets::body(t).h / t.m.menu_row_h).max(1) as usize
}

/// The first row to show so `sel` is in view, moving `top` as little as
/// it can.
pub fn menu_top(fit: usize, total: usize, sel: usize, top: usize) -> usize {
    let top = top.min(total.saturating_sub(fit));
    if sel < top {
        sel
    } else if sel >= top + fit {
        sel + 1 - fit
    } else {
        top
    }
}

/// Home's menu laid out over the body, from its top, `top` the first row
/// shown. Rows that don't fit scroll, with a bar in the right margin.
pub fn menu_place(t: &Theme, rows: &[MenuRow], top: usize) -> MenuPlace {
    let body = widgets::body(t);
    let keys_w = rows
        .iter()
        .map(|r| widgets::pills_w(t, r.keys))
        .max()
        .unwrap_or(0);
    let fit = menu_fit(t);
    let total = rows.len();
    let top = top.min(total.saturating_sub(fit));
    let h = t.m.menu_row_h;
    let bar = if total > fit { t.m.scrollbar_w } else { 0 };
    let (x, w) = (t.m.margin, t.m.width - 2 * t.m.margin - bar);
    let rows = (top..total.min(top + fit))
        .map(|i| (i, Rect::new(x, body.y + (i - top) as i32 * h, w, h)))
        .collect();
    MenuPlace {
        rows,
        keys_w,
        top,
        fit,
        total,
    }
}

/// Home's menu over the grid: its rows with their keys, and the menu chip
/// lit.
pub fn draw_menu(c: &mut Canvas, t: &Theme, rows: &[MenuRow], sel: usize, top: usize) {
    let place = menu_place(t, rows, top);
    c.clear(widgets::body(t), t.c.bg);
    // The chip on 8 says whose menu it is.
    for &(i, rr) in &place.rows {
        let r = &rows[i];
        widgets::menu_row(
            c,
            t,
            rr,
            &r.row(t),
            r.keys,
            place.keys_w,
            i == sel,
            r.dim,
            None,
        );
    }
    if let (Some(&(_, first)), Some(&(_, last))) = (place.rows.first(), place.rows.last()) {
        let track = Rect::new(first.x, first.y, first.w, last.bottom() - first.y);
        widgets::scrollbar(c, t, track, place.top, place.fit, place.total);
    }
    widgets::action_bar(c, t, &chips(true, false));
}

/// Home's chips: Apps on 4 (home has no Esc to keep it for), Back there in
/// an open folder, Find in the middle on 6, the menu on 8, lit while it is
/// open.
pub fn chips(menu_open: bool, in_folder: bool) -> [widgets::Chip<'static>; 5] {
    use widgets::{Chip, Look};
    let none = Chip::default();
    let chip = |icon, word| Chip {
        icon,
        word,
        look: Look::Normal,
    };
    let menu = Chip {
        icon: "menu",
        word: "",
        look: if menu_open { Look::On } else { Look::Normal },
    };
    // Under the menu its own chip alone shows, lit, as in every app.
    if menu_open {
        return [none, none, none, none, menu];
    }
    [
        if in_folder {
            chip("arrow-left", "Back")
        } else {
            chip("arrow-left-right", "Apps")
        },
        none,
        chip("search", "Find"),
        none,
        menu,
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Nav,
    Search,
}

#[derive(Clone)]
pub enum Icon {
    /// A system app's symbol (`Icon=gh0st:`), in the theme's own colours.
    System { name: &'static str },
    /// A baked symbol on a badge in theme tint `tint`.
    Symbol { name: &'static str, tint: usize },
    /// The app's own PNG. Shared, so a rescan reuses it instead of decoding
    /// again.
    Picture(Rc<Picture>),
    /// No usable icon: the first letter of the name.
    Letter { tint: usize },
}

pub struct Picture {
    /// Empty for a folder's art, which has no file.
    path: PathBuf,
    /// Decoded the first time the picture draws, so a list of hundreds costs
    /// a header read for each app until the user scrolls to it.
    art: OnceCell<Option<Art>>,
}

/// A picture scaled once for each badge size.
pub struct Art {
    pub large: Image,
    pub small: Image,
    /// For a top-bar slot.
    pub tiny: Image,
}

/// The large and small badges' picture sizes, an inset inside each, and a
/// bar slot's.
#[derive(Clone, Copy)]
pub struct ArtSizes {
    large: i32,
    small: i32,
    tiny: i32,
}

impl ArtSizes {
    pub fn new(t: &Theme) -> ArtSizes {
        ArtSizes {
            large: t.m.badge - 6,
            small: t.m.badge_small - 4,
            tiny: t.m.slot_icon,
        }
    }
}

impl Picture {
    pub fn art(&self, s: ArtSizes) -> Option<&Art> {
        self.art
            .get_or_init(|| {
                if self.path.as_os_str().is_empty() {
                    return None;
                }
                let sizes = [s.large, s.small, s.tiny].map(|v| v as u32);
                let [large, small, tiny] = gh0st_ui::image::load_png_sizes(&self.path, &sizes)
                    .ok()?
                    .try_into()
                    .ok()?;
                Some(Art { large, small, tiny })
            })
            .as_ref()
    }
}

/// The row layout's centre and side cards for a picture. The picture fills
/// the card, its corners rounded as the card's, so an app's square art
/// reads as a card, as in stock's slider.
pub type Cards = (Image, Image);

/// A picture's cards; None once they failed, so the file isn't read again.
type CardsFor = (Rc<Picture>, Option<Rc<Cards>>);

/// Cards kept decoded: the row shows five at most, mid-slide.
const ROW_CARDS: usize = 8;

fn row_cards(path: &std::path::Path, t: &Theme) -> Option<Cards> {
    let sizes = [t.m.row_card, t.m.row_card_side];
    let [mut big, mut side] = gh0st_ui::image::load_png_sizes(path, &sizes.map(|v| v as u32))
        .ok()?
        .try_into()
        .ok()?;
    big.round(t.m.row_card_r);
    side.round(t.m.row_card_r * t.m.row_card_side / t.m.row_card);
    Some((big, side))
}

impl Icon {
    /// An app's own PNG, decoded when it first draws. Only its header is read
    /// now: a file that isn't a PNG gets a letter instead.
    pub fn picture(path: &std::path::Path) -> Result<Icon, String> {
        if !gh0st_ui::image::png_file_ok(path) {
            return Err(format!("{}: not a usable PNG", path.display()));
        }
        Ok(Icon::Picture(Rc::new(Picture {
            path: path.to_path_buf(),
            art: OnceCell::new(),
        })))
    }
}

pub struct Entry {
    pub id: String,
    pub name: String,
    /// The second line in the list layout (`Comment=`). May be empty.
    pub note: String,
    pub icon: Icon,
    /// The number from the app's notice, on its badge. 0: none.
    pub count: u32,
    /// The folder it sits in on home. Empty: on home itself.
    pub folder: String,
    /// A folder's tile, made by home from its apps. Its `id` and `name` are
    /// the folder's name.
    pub is_folder: bool,
    /// The scan that first saw the app, newest highest, for
    /// [`Sort::Installed`]. A folder's tile takes its newest app's.
    pub seen: u64,
}

const GLIDE_MS: u64 = 80;
const SLIDE_MS: u64 = 180;
const ROW_MS: u64 = 140;

/// Where each item sits, worked out once from the theme.
#[derive(Clone, Copy, Debug)]
struct Geo {
    cols: usize,
    rows: usize,
    grid: Rect,
    tile_w: i32,
    tile_h: i32,
    gap: i32,
    list: Rect,
    list_rows: usize,
    row_h: i32,
    /// The row layout: the middle of the screen, where the cards' bottoms
    /// line up, and the sizes from the theme.
    row_cx: i32,
    row_bottom: i32,
    row_card: i32,
    row_card_side: i32,
    row_pitch: i32,
}

impl Geo {
    fn new(t: &Theme) -> Geo {
        let area = widgets::grid(t);
        let (cols, rows) = (t.m.cols, t.m.rows);
        let tile_w = (area.w - (cols - 1) * t.m.gap) / cols;
        let tile_h = (area.h - (rows - 1) * t.m.gap) / rows;
        // Spread the rounding left over by the division into the margin.
        let x0 = area.x + (area.w - (cols * tile_w + (cols - 1) * t.m.gap)) / 2;
        let (list, list_rows) = widgets::rows_area(t, t.m.app_row_h);
        // The centre card and its name, as one block in the middle of the
        // body.
        let body = widgets::body(t);
        let block = t.m.row_card + t.m.row_label_gap + t.f.small_bold.cap();
        Geo {
            cols: cols as usize,
            rows: rows as usize,
            grid: Rect::new(x0, area.y, area.w - 2 * (x0 - area.x), area.h),
            tile_w,
            tile_h,
            gap: t.m.gap,
            list: Rect::new(list.x, list.y, list.w - t.m.scrollbar_w, list.h),
            list_rows,
            row_h: t.m.app_row_h,
            row_cx: t.m.width / 2,
            row_bottom: body.y + (body.h - block) / 2 + t.m.row_card,
            row_card: t.m.row_card,
            row_card_side: t.m.row_card_side,
            row_pitch: t.m.row_pitch,
        }
    }

    /// The row's card `k` places from the middle. ±2 are off the screen,
    /// where a slide brings cards in from and takes them out to.
    fn card(&self, k: i32) -> Rect {
        let size = if k == 0 {
            self.row_card
        } else {
            self.row_card_side
        };
        let cx = self.row_cx + k * self.row_pitch;
        Rect::new(cx - size / 2, self.row_bottom - size, size, size)
    }

    fn tile(&self, slot: usize) -> Rect {
        let (col, row) = ((slot % self.cols) as i32, (slot / self.cols) as i32);
        Rect::new(
            self.grid.x + col * (self.tile_w + self.gap),
            self.grid.y + row * (self.tile_h + self.gap),
            self.tile_w,
            self.tile_h,
        )
    }

    fn row(&self, slot: i32) -> Rect {
        Rect::new(
            self.list.x,
            self.list.y + slot * self.row_h,
            self.list.w,
            self.row_h,
        )
    }
}

#[derive(Clone, Copy, Debug)]
enum Motion {
    /// The selection frame moves from `from` to the selected item.
    Glide { from: Rect },
    /// The grid changes page. `dir` is +1 for the next page down.
    Page { from_top: usize, dir: i32 },
    /// The list scrolls. Rows start `from_px` lower than where they end,
    /// and the frame glides from `from`.
    Scroll { from_px: i32, from: Rect },
    /// The row moves one card: each starts one place `dir` from its own.
    Slide { dir: i32 },
    /// A folder opens (`dir` +1) or closes (-1): the level's items slide in
    /// from that side.
    Level { dir: i32 },
}

type Anim = motion::Anim<Motion>;

pub struct Home {
    layout: Layout,
    sort: Sort,
    mode: Mode,
    query: LineEdit,
    entries: Vec<Entry>,
    /// The pins file's lines: an app's file, or `folder:<name>`.
    pins: Vec<String>,
    /// The folder open, by name. None: home itself.
    open: Option<String>,
    /// Indices into `entries`, in the order shown.
    shown: Vec<usize>,
    /// Index into `shown`.
    selected: usize,
    /// First item of `shown` on screen.
    top: usize,
    geo: Geo,
    /// Picture sizes, for folder art.
    art: ArtSizes,
    /// The row's cards, most recent first: decoded as they come into view,
    /// so a row of hundreds holds a handful.
    cards: RefCell<Vec<CardsFor>>,
    animations: bool,
    anim: Option<Anim>,
    /// The selected name, sliding once when it is too long.
    marquee: Marquee,
    /// Something lies over home, such as its menu: nothing slides.
    covered: bool,
}

impl Home {
    pub fn new(entries: Vec<Entry>, pins: &[String], layout: Layout, t: &Theme) -> Home {
        let mut h = Home {
            layout,
            sort: Sort::Default,
            mode: Mode::Nav,
            query: LineEdit::new(),
            entries: with_folders(entries, ArtSizes::new(t)),
            pins: pins.to_vec(),
            open: None,
            shown: Vec::new(),
            selected: 0,
            top: 0,
            geo: Geo::new(t),
            art: ArtSizes::new(t),
            cards: RefCell::new(Vec::new()),
            animations: true,
            marquee: Marquee::default(),
            covered: false,
            anim: None,
        };
        h.refilter();
        h
    }

    pub fn sort(&self) -> Sort {
        self.sort
    }

    /// Orders the level again, keeping what is selected.
    pub fn set_sort(&mut self, sort: Sort) {
        if self.sort == sort {
            return;
        }
        let selected = self.shown.get(self.selected).copied();
        self.sort = sort;
        self.refilter();
        if let Some(pos) = selected.and_then(|entry| self.shown.iter().position(|&i| i == entry)) {
            self.select(pos);
        }
    }

    /// The folder open, if one is.
    pub fn open_folder(&self) -> Option<&str> {
        self.open.as_deref()
    }

    /// Opens the selected folder: its apps take home's place.
    pub fn enter_folder(&mut self, now: u64) -> bool {
        let Some(name) = self
            .selected()
            .filter(|e| e.is_folder)
            .map(|e| e.id.clone())
        else {
            return false;
        };
        self.open = Some(name);
        self.refilter();
        self.slide_level(1, now);
        true
    }

    /// Back to home, on the folder's tile.
    pub fn leave_folder(&mut self, now: u64) -> bool {
        let Some(name) = self.open.take() else {
            return false;
        };
        self.refilter();
        if let Some(pos) = self
            .shown
            .iter()
            .position(|&i| self.entries[i].is_folder && self.entries[i].id == name)
        {
            self.select(pos);
        }
        self.slide_level(-1, now);
        true
    }

    fn slide_level(&mut self, dir: i32, now: u64) {
        self.anim = self.animations.then_some(Anim {
            start: now,
            ms: SLIDE_MS,
            motion: Motion::Level { dir },
        });
    }

    /// How far the items sit from their places while a level slides in: a
    /// quarter of the grid's width, closing to none.
    fn level_dx(&self, now: u64) -> i32 {
        match self.anim {
            Some(
                a @ Anim {
                    motion: Motion::Level { dir },
                    ..
                },
            ) => {
                let d = (self.geo.grid.w / 4) as f32;
                (dir as f32 * d * (1.0 - a.progress(now))).round() as i32
            }
            _ => 0,
        }
    }

    pub fn set_animations(&mut self, on: bool) {
        self.animations = on;
        if !on {
            self.anim = None;
        }
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn set_layout(&mut self, layout: Layout) {
        if layout != self.layout {
            self.anim = None;
        }
        if layout != Layout::Row {
            self.cards.get_mut().clear();
        }
        self.layout = layout;
        self.keep_visible();
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn query(&self) -> &str {
        self.query.text()
    }

    /// Where the selection is among the tiles shown.
    pub fn index(&self) -> usize {
        self.selected
    }

    pub fn selected(&self) -> Option<&Entry> {
        self.shown.get(self.selected).map(|&i| &self.entries[i])
    }

    pub fn select(&mut self, index: usize) {
        self.selected = index.min(self.shown.len().saturating_sub(1));
        self.keep_visible();
    }

    /// Where the screen starts: the list's first row, the grid page's first
    /// tile, the row's middle card.
    pub fn top(&self) -> usize {
        self.top
    }

    /// How far a drag goes for one step, and whether it runs across: a
    /// list row, a grid row (a step is a page), a card in the row.
    pub fn pitch(&self) -> (i32, bool) {
        match self.layout {
            Layout::Grid => (self.geo.tile_h + self.geo.gap, false),
            Layout::List => (self.geo.row_h, false),
            Layout::Row => (self.geo.row_pitch, true),
        }
    }

    /// A drag moved the list `steps` rows, or the grid `steps` pages, on
    /// from where it started at `top0`. The selection stays on screen, and
    /// the screen follows the pointer with no motion of its own. True when
    /// anything moved. The row wraps, so a drag steps it as the arrows do.
    pub fn scroll_to(&mut self, top0: usize, steps: i32) -> bool {
        let n = self.shown.len();
        if n == 0 {
            return false;
        }
        let (top, sel) = (self.top, self.selected);
        let per = self.per_screen();
        match self.layout {
            Layout::List => {
                let last = n.saturating_sub(per) as i64;
                self.top = (top0 as i64 + steps as i64).clamp(0, last) as usize;
                self.selected = sel.clamp(self.top, (self.top + per - 1).min(n - 1));
            }
            Layout::Grid => {
                let last = (n - 1) / per;
                let page = (top0 / per) as i64 + steps as i64;
                self.top = page.clamp(0, last as i64) as usize * per;
                // The same slot on the new page, or the last tile.
                self.selected = (self.top + sel.saturating_sub(top) % per).min(n - 1);
            }
            Layout::Row => return false,
        }
        if (self.top, self.selected) != (top, sel) {
            self.anim = None;
            return true;
        }
        false
    }

    /// The `n`th item on screen (0-based), for the digit keys.
    pub fn select_on_screen(&mut self, n: usize) -> bool {
        if self.layout == Layout::Row {
            let Some(i) = self.row_item(n as i32 - 1).filter(|_| n < 3) else {
                return false;
            };
            self.selected = i;
            return true;
        }
        if n >= self.per_screen() || self.top + n >= self.shown.len() {
            return false;
        }
        self.selected = self.top + n;
        true
    }

    /// The item under `(x, y)` as the screen lies at rest: a tile, a row,
    /// or one of the row's three cards.
    pub fn item_at(&self, x: i32, y: i32) -> Option<usize> {
        let n = self.shown.len();
        let on = |s: usize| (self.top + s < n).then_some(self.top + s);
        match self.layout {
            Layout::Grid => (0..self.per_screen())
                .find(|&s| self.geo.tile(s).contains(x, y))
                .and_then(on),
            Layout::List => (0..self.geo.list_rows)
                .find(|&s| self.geo.row(s as i32).contains(x, y))
                .and_then(on),
            Layout::Row => (-1..=1)
                .find(|&k| self.geo.card(k).contains(x, y))
                .and_then(|k| self.row_item(k)),
        }
    }

    /// The item `k` places from the selected one in the row. The row wraps,
    /// as stock's slider does, but never so far that one app shows twice:
    /// with too few apps, only real neighbours show.
    fn row_item(&self, k: i32) -> Option<usize> {
        let n = self.shown.len() as i32;
        let i = self.selected as i32 + k;
        if n > 2 * k.abs() {
            return Some(i.rem_euclid(n) as usize);
        }
        (0..n).contains(&i).then_some(i as usize)
    }

    /// Sets each app's badge number from `count` (by entry id). A folder
    /// shows the sum of its apps'.
    pub fn set_counts(&mut self, count: impl Fn(&str) -> u32) {
        for e in self.entries.iter_mut().filter(|e| !e.is_folder) {
            e.count = count(&e.id);
        }
        for i in 0..self.entries.len() {
            if self.entries[i].is_folder {
                self.entries[i].count = folder_count(&self.entries, &self.entries[i].id);
            }
        }
    }

    /// New app list after a rescan, keeping the selection on the same app.
    pub fn replace_entries(&mut self, entries: Vec<Entry>, pins: &[String]) {
        let keep = self.selected().map(|e| (e.id.clone(), e.is_folder));
        self.entries = with_folders(entries, self.art);
        self.pins = pins.to_vec();
        // The folder is gone once its last app moved out.
        if let Some(name) = &self.open
            && !self.entries.iter().any(|e| e.is_folder && e.id == *name)
        {
            self.open = None;
        }
        self.refilter();
        if let Some((id, folder)) = keep
            && let Some(pos) = self
                .shown
                .iter()
                .position(|&i| self.entries[i].id == id && self.entries[i].is_folder == folder)
        {
            self.select(pos);
        }
    }

    /// The folders on home, by name, in letter order.
    pub fn folders(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .entries
            .iter()
            .filter(|e| e.is_folder)
            .map(|e| e.id.clone())
            .collect();
        names.sort_by_cached_key(|n| n.to_lowercase());
        names
    }

    /// Selects app `id` where it now sits: itself on this level, else its
    /// folder's tile on home. False when neither shows.
    pub fn select_app(&mut self, id: &str) -> bool {
        let Some(folder) = self
            .entries
            .iter()
            .find(|e| !e.is_folder && e.id == id)
            .map(|e| e.folder.clone())
        else {
            return false;
        };
        let pos = self.shown.iter().position(|&i| {
            let e = &self.entries[i];
            (!e.is_folder && e.id == id) || (e.is_folder && e.id == folder)
        });
        match pos {
            Some(p) => {
                self.select(p);
                true
            }
            None => false,
        }
    }

    pub fn start_search(&mut self) {
        self.mode = Mode::Search;
    }

    pub fn type_char(&mut self, ch: char) {
        if self.query.insert(ch) {
            self.refilter();
        }
    }

    /// A key in search: it types, deletes or moves the caret. A caret move
    /// keeps the selection.
    pub fn search_key(&mut self, k: &Key) -> Outcome {
        let out = self.query.key(k);
        if out == Outcome::Changed {
            self.refilter();
        }
        out
    }

    /// Search: `d` results on, in their order, in every layout. The grid keeps
    /// moving one result at a time across row ends.
    pub fn walk(&mut self, d: i32, now: u64) {
        match self.layout {
            Layout::Grid => self.move_by(d, 0, now),
            Layout::List => self.move_by(0, d, now),
            Layout::Row => self.move_row(d, now),
        }
    }

    /// Esc in search: back to nav mode with every app shown.
    pub fn cancel_search(&mut self) {
        self.mode = Mode::Nav;
        self.query.clear();
        self.refilter();
    }

    fn per_screen(&self) -> usize {
        match self.layout {
            Layout::Grid => self.geo.cols * self.geo.rows,
            Layout::List => self.geo.list_rows,
            Layout::Row => 3,
        }
    }

    /// The selection frame's place for item `index` with the screen starting
    /// at `top`.
    fn frame(&self, index: usize, top: usize) -> Rect {
        match self.layout {
            Layout::Grid => self.geo.tile(index.saturating_sub(top)),
            Layout::List => self.geo.row(index as i32 - top as i32),
            Layout::Row => self.geo.card(0),
        }
    }

    /// Arrow movement. In the grid, left and right step to the next tile in
    /// reading order, wrapping between rows and pages; up and down move a row.
    /// In the list, up and down step and left and right jump a screen.
    pub fn move_by(&mut self, dx: i32, dy: i32, now: u64) {
        let n = self.shown.len();
        if n == 0 {
            return;
        }
        let (old, old_top) = (self.selected, self.top);
        if self.layout == Layout::Row {
            self.move_row(dx + 3 * dy, now);
            return;
        }
        let from = self.current_frame(now);
        let last = n - 1;
        let s = self.selected as i64;
        let target = match self.layout {
            Layout::Grid => {
                let cols = self.geo.cols as i64;
                if dx != 0 {
                    s + dx as i64
                } else if dy > 0 {
                    let next_row_start = (s / cols + 1) * cols;
                    if s + cols <= last as i64 {
                        s + cols
                    } else if next_row_start <= last as i64 {
                        last as i64
                    } else {
                        s
                    }
                } else if dy < 0 {
                    if s >= cols { s - cols } else { s }
                } else {
                    s
                }
            }
            Layout::List => s + dy as i64 + dx as i64 * self.geo.list_rows as i64,
            Layout::Row => s,
        };
        self.selected = target.clamp(0, last as i64) as usize;
        self.keep_visible();
        if !self.animations || self.selected == old {
            return;
        }
        let from = from.unwrap_or_else(|| self.frame(old, old_top));
        let motion = match self.layout {
            _ if self.top == old_top => Motion::Glide { from },
            Layout::Row => return,
            Layout::Grid => Motion::Page {
                from_top: old_top,
                dir: if self.top > old_top { 1 } else { -1 },
            },
            Layout::List => Motion::Scroll {
                from_px: (self.top as i32 - old_top as i32) * self.geo.row_h,
                from: Rect::new(from.x, from.y, from.w, from.h),
            },
        };
        let ms = match motion {
            Motion::Page { .. } => SLIDE_MS,
            _ => GLIDE_MS,
        };
        self.anim = Some(Anim {
            start: now,
            ms,
            motion,
        });
    }

    /// The row moves `d` cards, wrapping past either end once there are
    /// enough apps to fill it. One place slides; a jump lands at once.
    fn move_row(&mut self, d: i32, now: u64) {
        let n = self.shown.len() as i32;
        let s = self.selected as i32 + d;
        let to = if n >= 3 {
            s.rem_euclid(n)
        } else {
            s.clamp(0, n - 1)
        };
        if to == self.selected as i32 {
            return;
        }
        self.selected = to as usize;
        self.top = self.selected;
        self.anim = (self.animations && d.abs() == 1).then_some(Anim {
            start: now,
            ms: ROW_MS,
            motion: Motion::Slide { dir: d },
        });
    }

    /// Where the frame is drawn right now, mid-glide included, so a quick
    /// second press starts from what the eye sees.
    fn current_frame(&self, now: u64) -> Option<Rect> {
        let a = self.anim?;
        let to = self.frame(self.selected, self.top);
        match a.motion {
            Motion::Glide { from } | Motion::Scroll { from, .. } => {
                Some(lerp_rect(from, to, a.progress(now)))
            }
            Motion::Page { .. } | Motion::Slide { .. } | Motion::Level { .. } => None,
        }
    }

    fn keep_visible(&mut self) {
        let per = self.per_screen();
        match self.layout {
            Layout::Grid => self.top = self.selected / per * per,
            Layout::List => {
                if self.selected < self.top {
                    self.top = self.selected;
                } else if self.selected >= self.top + per {
                    self.top = self.selected + 1 - per;
                }
                // Never leave empty rows at the bottom while items sit above.
                self.top = self.top.min(self.shown.len().saturating_sub(per));
            }
            Layout::Row => self.top = self.selected,
        }
    }

    /// Where `e` is in the pins. A stale pin matches nothing, so it is
    /// skipped.
    fn pin(&self, e: &Entry) -> Option<usize> {
        let key = pin_key(e);
        self.pins.iter().position(|p| *p == key)
    }

    /// One level's items: home's folders and apps in none, or a folder's
    /// apps. Pins lead, in pin order; the rest follow the sort, and keep the
    /// order they came in where it ties.
    fn level(&self, folder: &str) -> Vec<usize> {
        let mut items: Vec<usize> = (0..self.entries.len())
            .filter(|&i| {
                let e = &self.entries[i];
                (e.is_folder && folder.is_empty()) || (!e.is_folder && e.folder == folder)
            })
            .collect();
        match self.sort {
            Sort::Default => {}
            Sort::Name => items.sort_by_cached_key(|&i| self.entries[i].name.to_lowercase()),
            Sort::Installed => items.sort_by_key(|&i| std::cmp::Reverse(self.entries[i].seen)),
        }
        items.sort_by_cached_key(|&i| self.pin(&self.entries[i]).unwrap_or(usize::MAX));
        items
    }

    fn refilter(&mut self) {
        if self.query.is_empty() {
            self.shown = self.level(self.open.as_deref().unwrap_or(""));
            self.selected = 0;
            self.top = 0;
            self.anim = None;
            return;
        }
        let q = self.query.text().to_lowercase();
        let mut ranked: Vec<(u8, usize)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.is_folder && self.open.as_ref().is_none_or(|f| e.folder == *f))
            .filter_map(|(i, e)| {
                let by_name = score(&e.name.to_lowercase(), &q);
                let by_id = score(&e.id.to_lowercase(), &q).map(|s| s + 1);
                by_name.into_iter().chain(by_id).min().map(|s| (s, i))
            })
            .collect();
        let pin = |i: usize| self.pin(&self.entries[i]).unwrap_or(usize::MAX);
        // "Keyboard" goes before "Keyboard Guide": the exact name leads, even
        // a pin, and of names that match alike, the one with fewer words.
        ranked.sort_by_cached_key(|&(s, i)| {
            let name = self.entries[i].name.to_lowercase();
            let words = name.split_whitespace().count();
            (s, name != q, pin(i), words, i)
        });
        self.shown = ranked.into_iter().map(|(_, i)| i).collect();
        self.selected = 0;
        self.top = 0;
        self.anim = None;
    }

    /// Something lies over home, such as its menu or a card: no name
    /// slides under it.
    pub fn set_covered(&mut self, on: bool) {
        self.covered = on;
    }

    /// When a long name next slides. Apart from [`next_frame`]
    /// (Home::next_frame): a slide steps a pixel at a time and needs no
    /// paced frames.
    pub fn marquee_at(&self) -> Option<u64> {
        self.marquee.next_at()
    }

    /// True when a long name is due to slide, once per wake.
    pub fn marquee_due(&self, now: u64) -> bool {
        self.marquee.take_due(now)
    }

    /// A key may change what is selected: a long name starts from rest.
    /// True when one was sliding, so home must draw again.
    pub fn reset_marquee(&self) -> bool {
        self.marquee.reset()
    }

    /// When the next animation frame is due, if anything moves.
    pub fn next_frame(&self, now: u64) -> Option<u64> {
        self.anim.map(|a| a.next_frame(now))
    }

    /// Drops a finished animation. Called after each drawn frame.
    pub fn settle(&mut self, now: u64) {
        if self.anim.is_some_and(|a| a.done(now)) {
            self.anim = None;
        }
    }

    pub fn draw(&self, c: &mut Canvas, t: &Theme, status: &Status, now: u64) {
        c.clear(widgets::body(t), t.c.bg);
        match self.open.as_deref().filter(|_| self.mode == Mode::Nav) {
            Some(name) => {
                let bar = Status {
                    icon: "folder-open",
                    title: name,
                    ..*status
                };
                widgets::status_bar(c, t, &bar);
            }
            None => widgets::status_bar(c, t, status),
        }
        if self.shown.is_empty() {
            let msg = format!("No app matches \u{201c}{}\u{201d}", self.query.text());
            widgets::text_centre(c, t.f.body, widgets::content(t), &msg, t.c.muted);
        } else {
            let old = c.set_clip(widgets::body(t));
            // A long name slides once the selection rests and nothing
            // covers home.
            let glides = self.anim.is_some_and(|a| !a.done(now));
            let still = self.animations && !glides && !self.covered;
            let slide = still.then_some(&self.marquee);
            self.marquee.begin(now);
            match self.layout {
                Layout::Grid => self.draw_grid(c, t, now),
                Layout::List => self.draw_list(c, t, now, slide),
                Layout::Row => self.draw_row(c, t, now, slide),
            }
            self.marquee.end();
            c.set_clip(old);
        }
        match self.mode {
            Mode::Search => widgets::search_bar(c, t, self.query.text(), self.query.caret()),
            Mode::Nav => {
                widgets::action_bar(c, t, &chips(false, self.open.is_some()));
                // Which page of the grid: a scrollbar in the right margin, as
                // lists have, now that the keycaps fill the bar.
                if let Layout::Grid = self.layout {
                    let per = self.per_screen();
                    let (page, count) = (self.top / per, self.shown.len().div_ceil(per));
                    widgets::scrollbar(c, t, self.geo.grid, page, 1, count);
                }
            }
        }
    }

    fn item<'a>(&'a self, t: &Theme, index: usize, small: bool) -> AppItem<'a> {
        let e = &self.entries[self.shown[index]];
        AppItem {
            label: &e.name,
            note: &e.note,
            visual: visual(
                t,
                &e.icon,
                &e.name,
                if small { Size::Small } else { Size::Large },
            ),
            pinned: self.pin(e).is_some(),
            count: e.count,
            tag: None,
        }
    }

    /// Draws one grid page starting at `top`, shifted `(dx, dy)` pixels.
    fn grid_page(
        &self,
        c: &mut Canvas,
        t: &Theme,
        top: usize,
        dx: i32,
        dy: i32,
        frame: Option<Rect>,
    ) {
        let frame = frame.map(|f| Rect::new(f.x + dx, f.y + dy, f.w, f.h));
        if let Some(f) = frame {
            widgets::selection(c, t, f);
        }
        let per = self.per_screen();
        for index in top..(top + per).min(self.shown.len()) {
            let r = self.geo.tile(index - top);
            let r = Rect::new(r.x + dx, r.y + dy, r.w, r.h);
            let item = self.item(t, index, false);
            widgets::tile_content(c, t, r, &item, index == self.selected);
        }
    }

    fn draw_grid(&self, c: &mut Canvas, t: &Theme, now: u64) {
        let to = self.frame(self.selected, self.top);
        match self.anim {
            Some(
                a @ Anim {
                    motion: Motion::Page { from_top, dir },
                    ..
                },
            ) => {
                let p = a.progress(now);
                let dist = self.geo.grid.h + self.geo.gap;
                let shift = (dist as f32 * p).round() as i32;
                self.grid_page(c, t, from_top, 0, -dir * shift, None);
                self.grid_page(c, t, self.top, 0, dir * (dist - shift), Some(to));
            }
            Some(
                a @ Anim {
                    motion: Motion::Glide { from },
                    ..
                },
            ) => {
                let f = lerp_rect(from, to, a.progress(now));
                self.grid_page(c, t, self.top, 0, 0, Some(f));
            }
            _ => self.grid_page(c, t, self.top, self.level_dx(now), 0, Some(to)),
        }
    }

    /// The row: the selected app's card in the middle, a neighbour either
    /// side, each with its name under it. Mid-slide, each card moves and
    /// grows or shrinks from one place `dir` over, and the ones leaving or
    /// arriving come from off the screen.
    /// `icon`'s row cards, decoded the first time it comes into view. None:
    /// not a picture with a file, so the row draws the large art.
    fn cards(&self, t: &Theme, icon: &Icon) -> Option<Rc<Cards>> {
        let Icon::Picture(p) = icon else {
            return None;
        };
        if p.path.as_os_str().is_empty() {
            return None;
        }
        let mut cards = self.cards.borrow_mut();
        if let Some(i) = cards.iter().position(|(q, _)| Rc::ptr_eq(q, p)) {
            let hit = cards.remove(i);
            let out = hit.1.clone();
            cards.insert(0, hit);
            return out;
        }
        let made = row_cards(&p.path, t).map(Rc::new);
        cards.insert(0, (p.clone(), made.clone()));
        cards.truncate(ROW_CARDS);
        made
    }

    fn draw_row(&self, c: &mut Canvas, t: &Theme, now: u64, slide: Option<&Marquee>) {
        let (dir, p) = match self.anim {
            Some(
                a @ Anim {
                    motion: Motion::Slide { dir },
                    ..
                },
            ) => (dir, a.progress(now)),
            _ => (0, 1.0),
        };
        let dx = self.level_dx(now);
        for k in -2..=2 {
            let from = k + dir;
            let shows = |j: i32| (-1..=1).contains(&j);
            if !(-2..=2).contains(&from) || !(shows(k) || shows(from)) {
                continue;
            }
            let Some(index) = self.row_item(k) else {
                continue;
            };
            let r = lerp_rect(self.geo.card(from), self.geo.card(k), p);
            let r = Rect::new(r.x + dx, r.y, r.w, r.h);
            let centre = k == 0;
            let e = &self.entries[self.shown[index]];
            let big = r.w >= (self.geo.row_card + self.geo.row_card_side) / 2;
            let cards = self.cards(t, &e.icon);
            let v = match &cards {
                Some(c) => Visual::Image(if big { &c.0 } else { &c.1 }),
                None => visual(t, &e.icon, &e.name, Size::Large),
            };
            widgets::badge(c, t, r, &v, centre);
            widgets::count_badge(c, t, r, e.count);
            let f = if centre { t.f.small_bold } else { t.f.small };
            let col = if centre { t.c.fg } else { t.c.soft() };
            // A pin mark goes before the name, as the pair stays centred.
            let s = IconSize::Tiny as i32;
            let pin = if self.pin(e).is_some() { s + 3 } else { 0 };
            let room = self.geo.row_pitch - 8 - pin;
            let w = f.measure(&e.name).min(room);
            let x = r.x + r.w / 2 - (pin + w) / 2;
            let y = self.geo.row_bottom + t.m.row_label_gap + f.cap();
            if pin > 0 {
                let pc = if centre { t.c.accent } else { t.c.muted };
                icon::draw(c, "pin", IconSize::Tiny, x, y - (f.cap() + s) / 2, pc);
            }
            let over = f.measure(&e.name) - room;
            let dx = match slide {
                Some(m) if centre && over > 0 => {
                    m.offset(t, &e.name, Rect::new(x + pin, y, room, 0), over)
                }
                _ => 0,
            };
            f.draw_slid(c, x + pin, y, &e.name, room, dx, col);
        }
    }

    fn draw_list(&self, c: &mut Canvas, t: &Theme, now: u64, slide: Option<&Marquee>) {
        let to = self.frame(self.selected, self.top);
        let (frame, offset) = match self.anim {
            Some(
                a @ Anim {
                    motion: Motion::Glide { from },
                    ..
                },
            ) => (lerp_rect(from, to, a.progress(now)), 0),
            Some(
                a @ Anim {
                    motion: Motion::Scroll { from_px, from },
                    ..
                },
            ) => {
                let p = a.progress(now);
                (lerp_rect(from, to, p), lerp(from_px, 0, p))
            }
            _ => (to, 0),
        };
        let dx = self.level_dx(now);
        let frame = Rect::new(frame.x + dx, frame.y, frame.w, frame.h);
        let old = c.set_clip(self.geo.list.intersect(&c.clip()));
        widgets::selection(c, t, frame);
        // Rows from one above to one below the screen, so a scroll never
        // shows a gap at either edge.
        let rows = self.geo.list_rows as i32;
        for slot in -1..=rows {
            let index = self.top as i32 + slot;
            if index < 0 || index as usize >= self.shown.len() {
                continue;
            }
            let r = self.geo.row(slot);
            let r = Rect::new(r.x + dx, r.y + offset, r.w, r.h);
            let item = self.item(t, index as usize, true);
            let selected = index as usize == self.selected;
            widgets::app_row_content(c, t, r, &item, selected, slide);
        }
        c.set_clip(old);
        let track = self.geo.list;
        widgets::scrollbar(c, t, track, self.top, self.geo.list_rows, self.shown.len());
    }
}

/// An item's line in the pins file: an app's file, or `folder:<name>`.
pub fn pin_key(e: &Entry) -> String {
    if e.is_folder {
        format!("folder:{}", e.id)
    } else {
        e.id.clone()
    }
}

/// A folder's badge: its apps' counts added up.
fn folder_count(entries: &[Entry], name: &str) -> u32 {
    entries
        .iter()
        .filter(|e| !e.is_folder && e.folder == name)
        .map(|e| e.count)
        .sum()
}

/// Home's apps with a tile for each folder, where the folder's first app
/// sits in the app order. Pins don't change that order.
fn with_folders(apps: Vec<Entry>, art: ArtSizes) -> Vec<Entry> {
    let mut tiles: Vec<Entry> = Vec::new();
    for (i, e) in apps.iter().enumerate() {
        if e.folder.is_empty() || tiles.iter().any(|t| t.id == e.folder) {
            continue;
        }
        let inside: Vec<&Entry> = apps[i..].iter().filter(|a| a.folder == e.folder).collect();
        tiles.push(Entry {
            id: e.folder.clone(),
            name: e.folder.clone(),
            note: format!("{} apps", inside.len()),
            icon: folder_icon(&inside, art),
            count: folder_count(&apps, &e.folder),
            folder: String::new(),
            is_folder: true,
            seen: inside.iter().map(|a| a.seen).max().unwrap_or(0),
        });
    }
    // Tiles are in first-app order, so the next one waits for its first app.
    let mut out = Vec::with_capacity(apps.len() + tiles.len());
    let mut tiles = tiles.into_iter().peekable();
    for e in apps {
        if tiles.peek().is_some_and(|t| t.id == e.folder) {
            out.extend(tiles.next());
        }
        out.push(e);
    }
    out
}

/// A folder's icon: its first four apps' pictures in a 2x2, as a phone
/// draws one. Symbols and letters don't shrink well, so a folder of those
/// alone shows the folder symbol in the theme's colours.
fn folder_icon(apps: &[&Entry], sizes: ArtSizes) -> Icon {
    let arts: Vec<&Art> = apps
        .iter()
        .filter_map(|e| match &e.icon {
            Icon::Picture(p) => p.art(sizes),
            _ => None,
        })
        .take(4)
        .collect();
    if arts.is_empty() {
        return Icon::System { name: "folder" };
    }
    let big: Vec<&Image> = arts.iter().map(|a| &a.large).collect();
    let little: Vec<&Image> = arts.iter().map(|a| &a.small).collect();
    let art = Art {
        large: quad(&big, sizes.large),
        small: quad(&little, sizes.small),
        tiny: quad(&little, sizes.small),
    };
    Icon::Picture(Rc::new(Picture {
        path: PathBuf::new(),
        art: OnceCell::from(Some(art)),
    }))
}

/// Up to four pictures shrunk into the quarters of a `size` square.
fn quad(imgs: &[&Image], size: i32) -> Image {
    let n = (size * size) as usize;
    let mut out = Image {
        w: size,
        h: size,
        px: vec![0; n],
        alpha: vec![0; n],
    };
    let gap = (size / 14).max(1);
    let q = (size - gap) / 2;
    for (k, img) in imgs.iter().enumerate() {
        let s = shrink(img, q);
        let ox = (k as i32 % 2) * (q + gap) + (q - s.w) / 2;
        let oy = (k as i32 / 2) * (q + gap) + (q - s.h) / 2;
        for y in 0..s.h {
            for x in 0..s.w {
                let (si, di) = ((y * s.w + x) as usize, ((oy + y) * size + ox + x) as usize);
                out.px[di] = s.px[si];
                out.alpha[di] = s.alpha[si];
            }
        }
    }
    out
}

/// An area average of `img` into a `q` square, keeping its aspect.
fn shrink(img: &Image, q: i32) -> Image {
    let m = img.w.max(img.h).max(1);
    let (w, h) = ((img.w * q / m).max(1), (img.h * q / m).max(1));
    let mut px = Vec::with_capacity((w * h) as usize);
    let mut alpha = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        let (y0, y1) = (y * img.h / h, ((y + 1) * img.h / h).max(y * img.h / h + 1));
        for x in 0..w {
            let (x0, x1) = (x * img.w / w, ((x + 1) * img.w / w).max(x * img.w / w + 1));
            let (mut r, mut g, mut b, mut a, mut cnt) = (0u32, 0u32, 0u32, 0u32, 0u32);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = (sy * img.w + sx) as usize;
                    let (c, al) = (img.px[i] as u32, img.alpha[i] as u32);
                    // Weighted by alpha, so a transparent edge doesn't darken.
                    r += ((c >> 11) & 31) * al;
                    g += ((c >> 5) & 63) * al;
                    b += (c & 31) * al;
                    a += al;
                    cnt += 1;
                }
            }
            px.push(
                match (r.checked_div(a), g.checked_div(a), b.checked_div(a)) {
                    (Some(r), Some(g), Some(b)) => ((r << 11) | (g << 5) | b) as u16,
                    _ => 0,
                },
            );
            alpha.push((a / cnt.max(1)) as u8);
        }
    }
    Image { w, h, px, alpha }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// A grid tile or switcher card.
    Large,
    /// A list row.
    Small,
    /// A top-bar slot.
    Tiny,
}

/// How an app's icon draws at `size`.
pub fn visual<'a>(t: &Theme, icon: &'a Icon, name: &str, size: Size) -> Visual<'a> {
    let tint = |i: usize| t.c.tints[i % t.c.tints.len()];
    match icon {
        Icon::System { name } => Visual::System { icon: name },
        Icon::Symbol { name, tint: i } => Visual::Badge {
            icon: name,
            tint: tint(*i),
        },
        Icon::Picture(p) => match p.art(ArtSizes::new(t)) {
            Some(a) => Visual::Image(match size {
                Size::Large => &a.large,
                Size::Small => &a.small,
                Size::Tiny => &a.tiny,
            }),
            // The file changed or went since the header read.
            None => Visual::Letter {
                ch: name.chars().next().unwrap_or('?'),
                tint: tint(name.len()),
            },
        },
        Icon::Letter { tint: i } => Visual::Letter {
            ch: name.chars().next().unwrap_or('?'),
            tint: tint(*i),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(names: &[&str], layout: Layout) -> Home {
        let entries = names
            .iter()
            .map(|n| Entry {
                id: n.to_lowercase(),
                name: n.to_string(),
                note: String::new(),
                icon: Icon::Letter { tint: 0 },
                count: 0,
                folder: String::new(),
                is_folder: false,
                seen: 0,
            })
            .collect();
        Home::new(entries, &[], layout, &Theme::default())
    }

    #[test]
    fn pictures_decode_when_drawn_and_the_row_keeps_a_handful_of_cards() {
        let dir = std::env::temp_dir().join(format!("gh0st-pics-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("art.png");
        gh0st_ui::snapshot::write_png(&Canvas::new(8, 8), &png, 1).unwrap();
        let entries: Vec<Entry> = (0..40)
            .map(|i| {
                let path = dir.join(format!("{i}.png"));
                std::fs::copy(&png, &path).unwrap();
                Entry {
                    id: format!("app{i}"),
                    name: format!("App {i}"),
                    note: String::new(),
                    icon: Icon::picture(&path).unwrap(),
                    count: 0,
                    folder: String::new(),
                    is_folder: false,
                    seen: 0,
                }
            })
            .collect();
        let decoded = |h: &Home| {
            h.entries
                .iter()
                .filter(|e| matches!(&e.icon, Icon::Picture(p) if p.art.get().is_some()))
                .count()
        };
        let mut h = Home::new(entries, &[], Layout::Row, &Theme::default());
        h.set_animations(false);
        assert_eq!(decoded(&h), 0, "nothing decodes before a frame");
        for i in 0..40 {
            h.select(i);
            frame(&h, 0);
        }
        assert!(h.cards.borrow().len() <= ROW_CARDS);
        assert_eq!(decoded(&h), 0, "the row draws cards, not badge art");
        h.set_layout(Layout::Grid);
        assert!(h.cards.borrow().is_empty());
        frame(&h, 0);
        let n = decoded(&h);
        assert!(n > 0 && n <= h.per_screen(), "{n}: one page of the grid");
        // A file broken since its header read draws a letter, not a panic.
        let Icon::Picture(p) = &h.entries[0].icon else {
            panic!("a picture");
        };
        assert!(p.art.get().is_none(), "off the last page");
        std::fs::write(&p.path, b"\x89PNG\r\n\x1a\nbroken").unwrap();
        let t = Theme::default();
        assert!(matches!(
            visual(&t, &h.entries[0].icon, "App 0", Size::Large),
            Visual::Letter { .. }
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sort_by_name_keeps_pins_first_and_covers_folders() {
        let mut h = foldered(Layout::Grid);
        h.pins = vec!["store".into(), "terminal".into()];
        h.set_sort(Sort::Name);
        let ordered = names(&h);
        assert_eq!(&ordered[..2], &["Store", "Terminal"]);
        let mut rest = ordered[2..].to_vec();
        rest.sort_by_key(|s| s.to_lowercase());
        assert_eq!(&ordered[2..], rest.as_slice());
        h.set_sort(Sort::Default);
        assert_eq!(&names(&h)[..2], &["Store", "Terminal"]);
    }

    /// Settings and Music came in a later scan, Music the latest.
    fn installed() -> Home {
        let mut entries = foldered_entries();
        for e in &mut entries {
            e.seen = match e.id.as_str() {
                "settings" => 1,
                "music" => 2,
                _ => 0,
            };
        }
        let mut h = Home::new(entries, &["store".into()], Layout::Grid, &Theme::default());
        h.set_sort(Sort::Installed);
        h
    }

    #[test]
    fn installed_puts_the_newest_first_after_the_pins_and_folders_follow_their_newest() {
        let mut h = installed();
        // Media holds Music, the newest; the rest tie and keep their order.
        assert_eq!(
            names(&h),
            [
                "Store",
                "Media",
                "Settings",
                "Terminal",
                "SSH",
                "Files",
                "Notes",
                "Keyboard Guide"
            ]
        );
        let media = h
            .shown
            .iter()
            .position(|&i| h.entries[i].is_folder)
            .unwrap();
        h.select(media);
        h.enter_folder(0);
        assert_eq!(names(&h), ["Music", "Camera", "Recorder"]);
    }

    #[test]
    fn a_new_sort_orders_home_without_a_rescan_and_keeps_the_selection() {
        let mut h = installed();
        let ssh = h
            .shown
            .iter()
            .position(|&i| h.entries[i].id == "ssh")
            .unwrap();
        h.select(ssh);
        h.set_sort(Sort::Default);
        assert_eq!(names(&h)[..3], ["Store", "Terminal", "Settings"]);
        assert_eq!(h.selected().map(|e| e.id.as_str()), Some("ssh"));
    }

    /// TEN with Camera, Music and Recorder in "Media".
    fn foldered(layout: Layout) -> Home {
        Home::new(foldered_entries(), &[], layout, &Theme::default())
    }

    fn foldered_entries() -> Vec<Entry> {
        TEN.iter()
            .map(|n| Entry {
                id: n.to_lowercase(),
                name: n.to_string(),
                note: String::new(),
                icon: Icon::Letter { tint: 0 },
                count: 0,
                folder: if ["Camera", "Music", "Recorder"].contains(n) {
                    "Media".into()
                } else {
                    String::new()
                },
                is_folder: false,
                seen: 0,
            })
            .collect()
    }

    fn names(h: &Home) -> Vec<&str> {
        h.shown
            .iter()
            .map(|&i| h.entries[i].name.as_str())
            .collect()
    }

    #[test]
    fn a_folder_takes_its_first_apps_place_and_opens_to_its_apps() {
        let mut h = foldered(Layout::Grid);
        assert_eq!(
            names(&h),
            [
                "Terminal",
                "Settings",
                "Store",
                "SSH",
                "Media",
                "Files",
                "Notes",
                "Keyboard Guide"
            ]
        );
        h.select(4);
        assert!(h.enter_folder(0));
        assert_eq!(h.open_folder(), Some("Media"));
        assert_eq!(names(&h), ["Camera", "Music", "Recorder"]);
        assert_eq!(chips(false, true)[0].word, "Back");
        assert!(h.leave_folder(0));
        assert_eq!(h.index(), 4, "back on the folder's tile");
        assert!(!h.leave_folder(0), "nothing left to close");
    }

    #[test]
    fn search_on_home_finds_apps_in_folders_and_in_a_folder_its_own() {
        let mut h = foldered(Layout::Grid);
        h.start_search();
        for c in "me".chars() {
            h.type_char(c);
        }
        let found = names(&h);
        assert!(found.contains(&"Camera"));
        assert!(!found.contains(&"Media"));
        h.cancel_search();
        h.select(4);
        h.enter_folder(0);
        h.start_search();
        h.type_char('e');
        assert_eq!(
            names(&h),
            ["Camera", "Recorder"],
            "a folder's search stays in it"
        );
    }

    #[test]
    fn an_app_moved_into_a_folder_is_found_on_its_tile_and_inside() {
        let mut h = foldered(Layout::Grid);
        assert_eq!(h.folders(), ["Media"]);
        let mut all = foldered_entries();
        all[0].folder = "tools".into();
        h.replace_entries(all, &[]);
        assert_eq!(h.folders(), ["Media", "tools"], "letter order, any case");
        assert!(h.select_app("terminal"));
        let e = h.selected().unwrap();
        assert!(
            e.is_folder && e.id == "tools",
            "home selects the folder's tile"
        );
        h.enter_folder(0);
        assert!(h.select_app("terminal"));
        assert_eq!(h.selected().unwrap().id, "terminal");
        assert!(
            !h.select_app("camera"),
            "not in this folder, not on its level"
        );
        assert!(!h.select_app("gone"));
    }

    #[test]
    fn the_menu_scrolls_on_the_panel_and_fits_a_taller_screen() {
        let row = || MenuRow {
            label: "Row",
            choice: None,
            count: None,
            keys: "",
            dim: false,
        };
        let rows: Vec<MenuRow> = (0..7).map(|_| row()).collect();
        let panel = Theme::default();
        assert_eq!(menu_fit(&panel), 6);
        assert_eq!(menu_top(6, 7, 0, 0), 0);
        assert_eq!(menu_top(6, 7, 6, 0), 1, "the last row scrolls in");
        assert_eq!(menu_top(6, 7, 3, 1), 1, "a row in view moves nothing");
        assert_eq!(
            menu_top(6, 7, 0, 1),
            0,
            "wrapping to the first scrolls back"
        );
        let p = menu_place(&panel, &rows, 1);
        let shown: Vec<usize> = p.rows.iter().map(|&(i, _)| i).collect();
        assert_eq!(shown, [1, 2, 3, 4, 5, 6]);
        let (_, r) = p.rows[0];
        assert_eq!(
            p.row_at(r.x + 1, r.y + 1),
            Some(1),
            "a rect maps to its row"
        );
        let tall = Theme::sized(gh0st_ui::theme::MINT, 320, 240);
        let p = menu_place(&tall, &rows, 1);
        assert_eq!(p.rows.len(), 7, "all fit: nothing scrolls");
        assert_eq!(p.rows[0].0, 0);
    }

    #[test]
    fn a_folder_counts_its_apps_badges_and_closes_when_emptied() {
        let mut h = foldered(Layout::Grid);
        h.set_counts(|id| if id == "music" { 2 } else { 1 });
        let media = h.entries.iter().find(|e| e.is_folder).unwrap();
        assert_eq!(media.count, 4);
        h.select(4);
        h.enter_folder(0);
        let none = TEN
            .iter()
            .map(|n| Entry {
                id: n.to_lowercase(),
                name: n.to_string(),
                note: String::new(),
                icon: Icon::Letter { tint: 0 },
                count: 0,
                folder: String::new(),
                is_folder: false,
                seen: 0,
            })
            .collect();
        h.replace_entries(none, &[]);
        assert_eq!(h.open_folder(), None);
        assert_eq!(h.shown.len(), TEN.len());
    }

    #[test]
    fn a_folders_badge_adds_up_from_the_start_and_after_a_rescan() {
        let counted = || {
            let mut all = foldered_entries();
            for e in all.iter_mut().filter(|e| e.id == "music") {
                e.count = 2;
            }
            all
        };
        let media = |h: &Home| {
            h.entries
                .iter()
                .find(|e| e.is_folder)
                .map_or(0, |e| e.count)
        };
        let mut h = Home::new(counted(), &[], Layout::Grid, &Theme::default());
        assert_eq!(media(&h), 2);
        h.replace_entries(counted(), &[]);
        assert_eq!(media(&h), 2);
    }

    fn pinned(pins: &[&str]) -> Home {
        let pins: Vec<String> = pins.iter().map(|p| p.to_string()).collect();
        Home::new(foldered_entries(), &pins, Layout::Grid, &Theme::default())
    }

    #[test]
    fn a_pin_leads_its_own_level() {
        let mut h = pinned(&["recorder"]);
        assert_eq!(names(&h)[4], "Media", "an app's pin leaves its folder put");
        h.select(4);
        h.enter_folder(0);
        assert_eq!(names(&h), ["Recorder", "Camera", "Music"]);
        let h = pinned(&["folder:Media", "ssh"]);
        assert_eq!(names(&h)[..3], ["Media", "SSH", "Terminal"]);
        assert!(h.selected().is_some_and(|e| h.pin(e) == Some(0)));
    }

    #[test]
    fn a_stale_pin_is_skipped_and_an_old_list_orders_as_before() {
        let h = pinned(&["gone.desktop", "folder:Nothing", "notes"]);
        assert_eq!(names(&h)[0], "Notes");
        assert_eq!(names(&h).len(), 8);
        // Apps alone, as a pins file from before folders.
        let mut h = home(&TEN, Layout::Grid);
        let pins = ["ssh".to_string(), "store".to_string()];
        h.replace_entries(home(&TEN, Layout::Grid).entries, &pins);
        assert_eq!(names(&h)[..4], ["SSH", "Store", "Terminal", "Settings"]);
    }

    #[test]
    fn the_row_wraps_both_ways_like_stocks_slider() {
        let mut h = home(&TEN, Layout::Row);
        h.move_by(-1, 0, 0);
        assert_eq!(h.index(), 9, "left of the first is the last");
        h.move_by(1, 0, 0);
        assert_eq!(h.index(), 0);
        h.move_by(0, 1, 0);
        assert_eq!(h.index(), 3, "down jumps three");
        h.move_by(0, -1, 0);
        h.move_by(0, -1, 0);
        assert_eq!(h.index(), 7, "and wraps too");
    }

    #[test]
    fn the_row_never_shows_an_app_twice() {
        let mut two = home(&TEN[..2], Layout::Row);
        assert_eq!((two.row_item(-1), two.row_item(1)), (None, Some(1)));
        two.move_by(1, 0, 0);
        two.move_by(1, 0, 0);
        assert_eq!(two.index(), 1, "two apps stop at the ends");
        let three = home(&TEN[..3], Layout::Row);
        assert_eq!((three.row_item(-1), three.row_item(1)), (Some(2), Some(1)));
        assert_eq!(
            three.row_item(-2),
            None,
            "off-screen too: no repeat mid-slide"
        );
        let one = home(&TEN[..1], Layout::Row);
        assert_eq!((one.row_item(-1), one.row_item(1)), (None, None));
    }

    #[test]
    fn digits_open_the_rows_left_centre_and_right() {
        let mut h = home(&TEN, Layout::Row);
        assert!(h.select_on_screen(0));
        assert_eq!(h.index(), 9);
        let mut h = home(&TEN, Layout::Row);
        assert!(h.select_on_screen(2));
        assert_eq!(h.index(), 1);
        assert!(!h.select_on_screen(3));
        let mut two = home(&TEN[..2], Layout::Row);
        assert!(!two.select_on_screen(0), "nothing left of the first");
    }

    #[test]
    fn a_row_step_slides_and_a_jump_lands() {
        let mut h = home(&TEN, Layout::Row);
        h.move_by(1, 0, 0);
        assert!(h.next_frame(0).is_some());
        h.settle(1000);
        h.move_by(0, 1, 2000);
        assert!(h.next_frame(2000).is_none());
    }

    const TEN: [&str; 10] = [
        "Terminal",
        "Settings",
        "Store",
        "SSH",
        "Camera",
        "Files",
        "Music",
        "Recorder",
        "Notes",
        "Keyboard Guide",
    ];

    #[test]
    fn search_puts_a_name_before_a_longer_one_that_starts_with_it() {
        let find = |pins: &[&str], q: &str| {
            let mut h = home(&["Keyboard Guide", "Keyring", "Keyboard"], Layout::Grid);
            h.pins = pins.iter().map(|p| p.to_string()).collect();
            h.start_search();
            q.chars().for_each(|c| h.type_char(c));
            names(&h).join(", ")
        };
        assert_eq!(find(&[], "key"), "Keyring, Keyboard, Keyboard Guide");
        assert_eq!(find(&[], "Keyboard"), "Keyboard, Keyboard Guide");
        let pin = ["keyboard guide"];
        assert_eq!(find(&pin, "keyb"), "Keyboard Guide, Keyboard");
        assert_eq!(find(&pin, "keyboard"), "Keyboard, Keyboard Guide");
    }

    #[test]
    fn grid_left_and_right_step_through_tiles_across_rows_and_pages() {
        let mut h = home(&TEN, Layout::Grid);
        assert_eq!(h.per_screen(), 8);
        h.select(3);
        h.move_by(1, 0, 0);
        assert_eq!((h.selected, h.top), (4, 0), "right goes to the next row");
        h.select(7);
        h.move_by(1, 0, 1000);
        assert_eq!(
            (h.selected, h.top),
            (8, 8),
            "right past the page goes to the next page"
        );
        assert!(matches!(
            h.anim.unwrap().motion,
            Motion::Page {
                from_top: 0,
                dir: 1
            }
        ));
        h.settle(1000 + SLIDE_MS);
        h.move_by(-1, 0, 2000);
        assert_eq!(
            (h.selected, h.top),
            (7, 0),
            "left before the page goes back to the previous page"
        );
        assert!(matches!(
            h.anim.unwrap().motion,
            Motion::Page {
                from_top: 8,
                dir: -1
            }
        ));
        h.select(4);
        h.move_by(-1, 0, 0);
        assert_eq!((h.selected, h.top), (3, 0), "left goes to the previous row");
        h.select(0);
        h.move_by(-1, 0, 0);
        assert_eq!((h.selected, h.top), (0, 0), "nothing before the first");
        h.select(9);
        h.move_by(1, 0, 0);
        assert_eq!((h.selected, h.top), (9, 8), "nothing past the last");
    }

    #[test]
    fn grid_up_and_down_turn_the_page() {
        let mut h = home(&TEN, Layout::Grid);
        h.select(7);
        h.move_by(0, 1, 1000);
        assert_eq!((h.selected, h.top), (9, 8));
        assert!(matches!(
            h.anim.unwrap().motion,
            Motion::Page {
                from_top: 0,
                dir: 1
            }
        ));
        h.settle(1000 + SLIDE_MS);
        h.move_by(0, -1, 2000);
        assert_eq!((h.selected, h.top), (5, 0));
        assert!(matches!(
            h.anim.unwrap().motion,
            Motion::Page {
                from_top: 8,
                dir: -1
            }
        ));
    }

    #[test]
    fn grid_down_into_a_short_row_lands_on_its_last_tile() {
        let mut h = home(&TEN, Layout::Grid);
        h.select(7);
        h.move_by(0, 1, 0);
        assert_eq!(h.selected, 9, "row three has only two tiles");
        h.move_by(0, 1, 0);
        assert_eq!(h.selected, 9, "nothing below");
        h.move_by(0, -1, 0);
        assert_eq!(h.selected, 5);
    }

    #[test]
    fn list_scrolls_only_when_the_selection_leaves_the_screen() {
        let mut h = home(&TEN, Layout::List);
        let rows = h.per_screen();
        assert_eq!(rows, 3);
        h.move_by(0, 2, 0);
        assert_eq!(h.top, 0);
        h.move_by(0, 1, 0);
        assert_eq!((h.selected, h.top), (3, 1));
        h.move_by(-1, 0, 0);
        assert_eq!((h.selected, h.top), (0, 0));
    }

    #[test]
    fn a_drag_scrolls_the_list_by_rows_and_the_grid_by_pages() {
        let mut h = home(&TEN, Layout::List);
        // Three rows on screen: four on, the selection is pushed along.
        assert!(h.scroll_to(0, 4));
        assert_eq!((h.top, h.selected), (4, 4));
        // Past the end it stops with the last row at the foot.
        h.scroll_to(0, 40);
        assert_eq!((h.top, h.selected), (7, 7));
        // Back to the top: the selection stays in view at the foot.
        h.scroll_to(7, -9);
        assert_eq!((h.top, h.selected), (0, 2));
        assert!(!h.scroll_to(0, -1), "nothing above the first");
        let mut g = home(&TEN, Layout::Grid);
        let per = g.per_screen();
        g.select(1);
        assert!(g.scroll_to(0, 1));
        assert_eq!((g.top, g.selected), (per, (per + 1).min(9)));
        g.scroll_to(per, 5);
        assert_eq!(g.top, 9 / per * per, "the last page");
    }

    #[test]
    fn search_ranks_a_prefix_first_and_esc_brings_everything_back() {
        let mut h = home(&TEN, Layout::Grid);
        h.start_search();
        h.type_char('r');
        h.type_char('e');
        let names: Vec<&str> = h
            .shown
            .iter()
            .map(|&i| h.entries[i].name.as_str())
            .collect();
        assert_eq!(names[0], "Recorder");
        assert!(names.contains(&"Store"));
        assert!(!names.contains(&"Camera"));
        h.cancel_search();
        assert_eq!(h.mode(), Mode::Nav);
        assert_eq!(h.shown.len(), TEN.len());
    }

    #[test]
    fn a_caret_key_keeps_the_selection_and_up_down_walk_the_results() {
        use gh0st_core::keys::{Key, State, code};
        let key = |code, ch| Key {
            code,
            state: State::Press,
            ch,
            text: ch,
            shift: false,
            ctrl: false,
            alt: false,
            fn_: false,
        };
        let mut h = home(&TEN, Layout::Grid);
        h.start_search();
        for c in "er".chars() {
            h.type_char(c);
        }
        let found = h.shown.len();
        assert!(found > 2);
        h.walk(1, 0);
        h.walk(1, 0);
        assert_eq!(h.selected, 2, "one result at a time in the grid");
        assert_eq!(h.search_key(&key(code::LEFT, None)), Outcome::Moved);
        assert_eq!(h.selected, 2, "the caret moved, not the selection");
        assert_eq!(h.search_key(&key(30, Some('a'))), Outcome::Changed);
        assert_eq!(h.query(), "ear");
        assert_eq!(h.selected, 0, "a new query starts at the top");
        for _ in 0..TEN.len() {
            h.walk(1, 0);
        }
        assert_eq!(h.selected, h.shown.len() - 1);
        let mut l = home(&TEN, Layout::List);
        l.start_search();
        l.walk(1, 0);
        assert_eq!(l.selected, 1, "one row, not a screen");
    }

    #[test]
    fn search_walks_the_grid_in_order_across_row_ends() {
        let names = [
            "App 0", "App 1", "App 2", "App 3", "App 4", "App 5", "App 6", "App 7", "App 8",
            "App 9", "App 10", "App 11", "App 12", "App 13", "App 14", "App 15",
        ];
        let mut h = home(&names, Layout::Grid);
        assert_eq!(h.per_screen(), 8);
        h.start_search();
        h.type_char('a');
        assert_eq!(h.shown.len(), names.len());
        for expected in 1..names.len() {
            h.walk(1, 0);
            assert_eq!(h.selected, expected, "one result at a time past a row end");
        }
        for expected in (0..names.len() - 1).rev() {
            h.walk(-1, 0);
            assert_eq!(h.selected, expected, "and back past a row start");
        }
    }

    /// Draws home at `now` and returns the frame.
    fn frame(h: &Home, now: u64) -> Vec<u16> {
        let t = Theme::default();
        let mut c = Canvas::new(t.m.width, t.m.height);
        let status = Status {
            dock: &[],
            front: Some(0),
            icon: "",
            title: "",
            context: "",
            tabs: &[],
            front_tab: 0,
            item: None,
            clock: "9:41",
            battery: None,
            net: widgets::Net::None,
            bluetooth: false,
            tools: false,
            root: false,
            notices: 0,
        };
        h.draw(&mut c, &t, &status, now);
        c.pixels().to_vec()
    }

    /// The wakes a slide takes from `now`, drawing at each.
    fn slide_wakes(h: &Home, mut now: u64) -> u32 {
        let mut n = 0;
        while let Some(at) = h.marquee_at() {
            assert!(at > now && n < 400, "a wake every step, and an end");
            now = at;
            assert!(h.marquee_due(now));
            frame(h, now);
            n += 1;
        }
        n
    }

    const LONG: &str = "A very long name for an app that does not fit";

    #[test]
    fn a_long_selected_name_slides_once_in_the_list_and_the_row() {
        for layout in [Layout::List, Layout::Row] {
            let h = home(&[LONG, "Clock"], layout);
            let rest = frame(&h, 1000);
            assert_eq!(h.marquee_at(), Some(1000 + gh0st_ui::marquee::PAUSE_MS));
            frame(&h, 2500);
            assert_ne!(frame(&h, 3000), rest, "{layout:?} slides");
            let n = slide_wakes(&h, 3000);
            assert!(n > 2, "{layout:?}: {n}");
            assert_eq!(frame(&h, 60_000), rest, "{layout:?} rests");
            assert_eq!(h.marquee_at(), None, "{layout:?} wakes no more");
        }
    }

    #[test]
    fn a_name_that_fits_a_grid_or_a_cover_starts_nothing() {
        let short = home(&["Clock", LONG], Layout::List);
        frame(&short, 1000);
        assert_eq!(short.marquee_at(), None, "the selected name fits");
        let grid = home(&[LONG, "Clock"], Layout::Grid);
        frame(&grid, 1000);
        assert_eq!(grid.marquee_at(), None, "tiles never slide");
        let mut covered = home(&[LONG, "Clock"], Layout::List);
        covered.set_covered(true);
        frame(&covered, 1000);
        assert_eq!(covered.marquee_at(), None, "under a menu");
        let mut off = home(&[LONG, "Clock"], Layout::List);
        off.set_animations(false);
        frame(&off, 1000);
        assert_eq!(off.marquee_at(), None, "animations off");
    }

    #[test]
    fn a_name_reached_by_a_glide_slides_once_it_lands() {
        for layout in [Layout::List, Layout::Row] {
            let mut h = home(&["Clock", LONG], layout);
            frame(&h, 1000);
            h.reset_marquee();
            match layout {
                Layout::Row => h.move_row(1, 1000),
                _ => h.move_by(0, 1, 1000),
            }
            let mut now = 1000;
            while let Some(at) = h.next_frame(now) {
                now = at.max(now + 1);
                frame(&h, now);
                h.settle(now);
            }
            assert!(h.marquee_at().is_some(), "{layout:?}: the last frame asks");
        }
    }

    #[test]
    fn a_key_starts_the_slide_over() {
        let h = home(&[LONG, "Clock"], Layout::List);
        frame(&h, 1000);
        frame(&h, 3000);
        slide_wakes(&h, 3000);
        h.reset_marquee();
        frame(&h, 60_000);
        assert_eq!(h.marquee_at(), Some(60_000 + gh0st_ui::marquee::PAUSE_MS));
    }

    #[test]
    fn a_move_starts_a_glide_and_a_page_turn_starts_a_slide() {
        let mut h = home(&TEN, Layout::Grid);
        h.move_by(1, 0, 1000);
        assert!(matches!(h.anim.unwrap().motion, Motion::Glide { .. }));
        assert_eq!(h.next_frame(1000), Some(1000 + motion::FRAME_MS));
        h.settle(1000 + GLIDE_MS);
        assert!(h.anim.is_none());
        h.select(7);
        h.move_by(0, 1, 2000);
        assert!(matches!(
            h.anim.unwrap().motion,
            Motion::Page { dir: 1, .. }
        ));
    }

    #[test]
    fn the_last_frame_lands_exactly_and_nothing_moves_with_animations_off() {
        let mut h = home(&TEN, Layout::List);
        h.move_by(0, 1, 0);
        assert_eq!(h.next_frame(GLIDE_MS - 5), Some(GLIDE_MS));
        let a = h.anim.unwrap();
        assert_eq!(a.progress(GLIDE_MS), 1.0);
        h.set_animations(false);
        h.move_by(0, 1, 0);
        assert!(h.anim.is_none());
        assert_eq!(h.next_frame(0), None);
    }

    #[test]
    fn switching_layout_keeps_the_selection_on_screen() {
        let mut h = home(&TEN, Layout::List);
        h.select(9);
        h.set_layout(Layout::Grid);
        assert_eq!(h.top, 8);
        h.set_layout(Layout::List);
        assert!(h.top <= 9 && 9 < h.top + 4);
    }
}
