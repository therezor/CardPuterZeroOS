//! Drawing a page. Each call stacks below the last, inside the area the bars
//! leave, with the OS margins, fonts and colours. Pixel work goes through
//! [`Ui::canvas`].

use crate::field::TextField;
use crate::form::Form;
use crate::hit::{HitMap, Scroller, Target};
use crate::list::{List, Row, Scroll, Trail};
use gh0st_ui::font::Font;
use gh0st_ui::icon::{self, IconSize};
use gh0st_ui::marquee::Marquee;
use gh0st_ui::text::wrap;
use gh0st_ui::theme::Tone;
use gh0st_ui::widgets::{self, Trailing, Visual};
use gh0st_ui::{Canvas, Color, Rect, Theme};

pub struct Ui<'a> {
    c: &'a mut Canvas,
    t: &'a Theme,
    hits: &'a mut HitMap,
    area: Rect,
    y: i32,
    /// Where the selected row's label slides when it is too long: the
    /// runtime's, while nothing covers the page.
    slide: Option<&'a Marquee>,
    covered: bool,
}

impl<'a> Ui<'a> {
    pub(crate) fn new(
        c: &'a mut Canvas,
        t: &'a Theme,
        hits: &'a mut HitMap,
        area: Rect,
        slide: Option<&'a Marquee>,
        covered: bool,
    ) -> Ui<'a> {
        c.set_clip(area);
        c.fill(area, t.c.bg);
        Ui {
            c,
            t,
            hits,
            area,
            y: area.y + t.m.margin_v,
            slide,
            covered,
        }
    }

    /// True while the menu, Help, a dialog or the busy card is over the
    /// page.
    pub fn covered(&self) -> bool {
        self.covered
    }

    /// Marks `r` (screen pixels, clipped to the page) as `target` for a
    /// pointer, for what the page draws itself: a press there comes to
    /// [`Page::pointer`](crate::Page::pointer), or runs the command.
    pub fn hit(&mut self, r: Rect, target: Target) {
        self.hits.add(r.intersect(&self.area), target);
    }

    /// The page's whole area: the screen minus the bars it asked for.
    pub fn area(&self) -> Rect {
        self.area
    }

    /// What is left below the last thing drawn.
    pub fn rest(&self) -> Rect {
        Rect::new(
            self.area.x,
            self.y,
            self.area.w,
            (self.area.bottom() - self.y).max(0),
        )
    }

    pub fn theme(&self) -> &Theme {
        self.t
    }

    /// Raw pixels, clipped to the page's area. Coordinates are the screen's.
    pub fn canvas(&mut self) -> &mut Canvas {
        self.c
    }

    fn inner(&self) -> (i32, i32) {
        let x = self.area.x + self.t.m.margin + 3;
        (x, self.area.right() - self.t.m.margin - 3 - x)
    }

    fn line(&mut self, f: Font, h: i32, s: &str, color: Color) {
        let (x, w) = self.inner();
        widgets::text_in(self.c, f, Rect::new(x, self.y, w, h), s, color);
        self.y += h;
    }

    /// A page heading.
    pub fn heading(&mut self, s: &str) {
        let t = self.t;
        self.line(t.f.title, t.m.head_h, s, t.c.fg);
    }

    /// Body text, wrapped to the width.
    pub fn text(&mut self, s: &str) {
        let t = self.t;
        self.wrapped(t.f.body, t.m.text_h, s, t.c.fg);
    }

    /// Body text wrapped to at most `max` lines, so what follows stays on
    /// screen. The last line ends in an ellipsis when there is more.
    pub fn text_max(&mut self, s: &str, max: usize) {
        let t = self.t;
        let (_, w) = self.inner();
        let mut lines = wrap(t.f.body, s, w);
        if max > 0 && lines.len() > max {
            let rest = lines.split_off(max - 1).join(" ");
            lines.push(rest);
        }
        for l in lines {
            self.line(t.f.body, t.m.text_h, &l, t.c.fg);
        }
    }

    /// Text in face `f` and `color`, its lines `h` apart, wrapped to the
    /// width: for a page with a voice of its own, as setup's training.
    pub fn styled(&mut self, s: &str, f: Font, h: i32, color: Color) {
        self.wrapped(f, h, s, color);
    }

    /// The text column: where text starts, and how wide it wraps. For what
    /// a page draws by hand in line with its text.
    pub fn column(&self) -> (i32, i32) {
        self.inner()
    }

    /// Secondary text, smaller and softer, wrapped.
    pub fn note(&mut self, s: &str) {
        let t = self.t;
        self.wrapped(t.f.small, t.m.note_h, s, t.c.muted);
    }

    fn wrapped(&mut self, f: Font, h: i32, s: &str, color: Color) {
        let (_, w) = self.inner();
        for line in wrap(f, s, w) {
            self.line(f, h, &line, color);
        }
    }

    /// A small accent label over a group.
    pub fn section(&mut self, s: &str) {
        let (x, w) = self.inner();
        let h = self.t.m.menu_head_h;
        widgets::section(self.c, self.t, Rect::new(x - 9, self.y, w + 9, h), s);
        self.y += h;
    }

    /// A label and a value in two columns.
    pub fn readout(&mut self, label: &str, value: &str) {
        let (x, w) = self.inner();
        widgets::readout(
            self.c,
            self.t,
            Rect::new(x - 9, self.y, w + 9, self.t.m.line_h),
            label,
            value,
        );
        self.y += self.t.m.line_h;
    }

    /// `h` rows of the page, the whole width, for drawing by hand. What is
    /// drawn next stacks under them.
    pub fn take(&mut self, h: i32) -> Rect {
        let r = Rect::new(self.area.x, self.y, self.area.w, h.max(0));
        self.y += r.h;
        r
    }

    /// Draws `f` into `r` as a page of its own: its calls stack inside `r`
    /// from the top, a list in it fills it, and its spots are marked as
    /// usual. Clipped to this page.
    pub fn region<R>(&mut self, r: Rect, f: impl FnOnce(&mut Ui) -> R) -> R {
        let r = r.intersect(&self.area);
        self.c.set_clip(r);
        let out = {
            let mut sub = Ui {
                c: &mut *self.c,
                t: self.t,
                hits: &mut *self.hits,
                area: r,
                y: r.y + self.t.m.margin_v,
                slide: self.slide,
                covered: self.covered,
            };
            f(&mut sub)
        };
        self.c.set_clip(self.area);
        out
    }

    /// The rest of the page side by side, each part a [`region`](Ui::region)
    /// as wide as its [`Size`]. `f` hears each part and its index.
    pub fn columns(&mut self, sizes: &[Size], mut f: impl FnMut(&mut Ui, usize)) {
        let rest = self.rest();
        let fixed: i32 = sizes
            .iter()
            .map(|s| if let Size::Px(px) = s { *px } else { 0 })
            .sum();
        let shares: i32 = sizes
            .iter()
            .map(|s| if let Size::Share(n) = s { *n as i32 } else { 0 })
            .sum();
        let spare = (rest.w - fixed).max(0);
        let mut x = rest.x;
        let (mut given, mut used) = (0, 0);
        for (i, size) in sizes.iter().enumerate() {
            let w = match *size {
                Size::Px(px) => px,
                // The last share takes what rounding left of the spare.
                Size::Share(n) if shares > 0 => {
                    given += n as i32;
                    let w = if given == shares {
                        spare - used
                    } else {
                        spare * n as i32 / shares
                    };
                    used += w;
                    w
                }
                Size::Share(_) => 0,
            };
            self.region(Rect::new(x, rest.y, w, rest.h), |ui| f(ui, i));
            x += w;
        }
        self.y = rest.bottom();
    }

    /// Keys and what they do, centred on a line: `Enter open`, `Esc back`.
    /// A pointer press on one runs its command, or presses the key.
    pub fn keys(&mut self, keys: &[KeyHint]) {
        let t = self.t;
        let hints = hints(keys);
        let w = widgets::key_row_w(t, &hints);
        let x = self.area.x + (self.area.w - w) / 2;
        let y = self.y;
        widgets::key_row(self.c, t, x, y, &hints);
        self.key_hits(x, y, keys, &hints);
        self.y += t.m.pill_h + t.m.margin_v;
    }

    /// Marks each key of a key row drawn from `x`: its command, or the
    /// key its pill names. Pills for two keys, `f x`, are marked apart,
    /// and only when each names a key.
    fn key_hits(&mut self, mut x: i32, y: i32, keys: &[KeyHint], hints: &[widgets::Hint]) {
        let t = self.t;
        for (k, h) in keys.iter().zip(hints) {
            let kw = widgets::key_row_w(t, std::slice::from_ref(h));
            let whole = Rect::new(x, y, kw, t.m.pill_h);
            match k.command {
                Some(id) => self.hit(whole, Target::Command(id)),
                None => mark_key(self.hits, t, whole, self.area, k.key),
            }
            x += kw + widgets::KEY_ROW_GAP;
        }
    }

    /// Key pills from `x` on the line at `y`, as a control prints the keys
    /// that move it: `z c`. A pointer press on one presses its key, when
    /// each names one. Returns where they end.
    pub fn pills(&mut self, x: i32, y: i32, keys: &str) -> i32 {
        let end = widgets::pills(self.c, self.t, x, y, keys, widgets::Pill::Normal);
        let r = Rect::new(x, y, end - x, self.t.m.pill_h);
        mark_key(self.hits, self.t, r, self.area, keys);
        end
    }

    /// A [`Slider`](crate::Slider) across `r`, in `ink`: `theme().c.fg` on
    /// a page, `ON_PICTURE` over a picture. A pointer press on it comes to
    /// [`Page::pointer`](crate::Page::pointer) as `Target::Raw(id)`, and
    /// [`Slider::point`](crate::Slider::point) sets it there.
    pub fn slider(&mut self, r: Rect, s: &crate::Slider, ink: Color, id: u32) {
        widgets::slider(self.c, self.t, r, s.at(), s.stops(), s.ticked(), ink);
        // The knob's last stop is at the right edge: one more pixel takes it.
        self.hit(Rect::new(r.x, r.y, r.w + 1, r.h), Target::Raw(id));
    }

    /// A header: the title in bold, with a picture and a meta line beside
    /// it, a tag or keys on its right, and tags under it, as [`Header`]
    /// gives. A pointer press on a key runs its command, or presses it.
    pub fn header(&mut self, h: &Header) {
        let t = self.t;
        let (x, w) = self.inner();
        let hints = hints(h.keys);
        let spec = widgets::Header {
            picture: h.picture.as_ref(),
            title: h.title,
            meta: h.meta,
            tag: h.tag,
            keys: &hints,
            tags: h.tags,
        };
        let r = Rect::new(x, self.y, w, widgets::header_h(t, &spec));
        let keys_x = widgets::header(self.c, t, r, &spec);
        self.key_hits(keys_x, r.y, h.keys, &hints);
        self.y = r.bottom();
    }

    /// Empty space, in pixels.
    pub fn space(&mut self, px: i32) {
        self.y += px;
    }

    /// Large text, centred in what is left. For a number or a short word.
    pub fn big(&mut self, s: &str) {
        let r = self.rest();
        let f = self.t.f.big;
        widgets::text_centre(self.c, f, r, s, self.t.c.fg);
        self.y = r.bottom();
    }

    /// An icon and a line of text, centred in what is left. For an empty or
    /// waiting state.
    pub fn message(&mut self, icon_name: &str, s: &str) {
        let r = self.rest();
        let size = IconSize::Large as i32;
        let top = r.y + (r.h - size - 26) / 2;
        icon::draw(
            self.c,
            icon_name,
            IconSize::Large,
            r.x + (r.w - size) / 2,
            top,
            self.t.c.muted,
        );
        let text = Rect::new(r.x, top + size + 6, r.w, 20);
        widgets::text_centre(self.c, self.t.f.body, text, s, self.t.c.muted);
        self.y = r.bottom();
    }

    /// A message that fills the rest: an icon in a tone (none: muted), a line,
    /// a note, and the keys that act on it: `&[("Enter", "scan")]`. A
    /// pointer press on a key presses it.
    pub fn notice(
        &mut self,
        icon_name: &str,
        tone: Option<Tone>,
        text: &str,
        note: &str,
        keys: &[(&str, &str)],
    ) {
        let r = self.rest();
        let keys: Vec<KeyHint> = keys
            .iter()
            .map(|&(key, label)| KeyHint::new(key, label))
            .collect();
        let hints = hints(&keys);
        let m = widgets::Message {
            icon: icon_name,
            tone,
            text,
            note,
            keys: &hints,
        };
        if let Some((x, y)) = widgets::message(self.c, self.t, r, &m) {
            self.key_hits(x, y, &keys, &hints);
        }
        self.y = r.bottom();
    }

    /// A labelled bar: how far a job has come, 0 to 100. `None` while that
    /// isn't known: a segment at `phase` (0 to 255), moved only while shown.
    pub fn progress(&mut self, label: &str, value: Option<u8>, phase: u8) {
        let (x, w) = self.inner();
        let r = Rect::new(x, self.y, w, self.t.m.progress_h);
        widgets::progress(self.c, self.t, r, label, value, phase);
        self.y = r.bottom() + self.t.m.block_gap;
    }

    /// Rows with `list`'s selection, scrolled to keep it in view. A long list
    /// fills the rest of the page; a short one leaves room below it.
    pub fn list(&mut self, list: &List, rows: &[Row]) {
        let t = self.t;
        let tall = rows.iter().any(|r| r.note.is_some());
        let row_h = if tall { t.m.app_row_h } else { t.m.row_h };
        // First on the page: use the whole area and centre the rows, as the
        // shell's lists do. Below other content: start under it.
        let alone = self.y == self.area.y + t.m.margin_v;
        let rest = if alone { self.area } else { self.rest() };
        let visible = (rest.h / row_h).max(1) as usize;
        let id = self.hits.next_list();
        if let Some(f) = self.hits.take_scroll(false, id) {
            list.scroll_to(f);
        }
        let first = list.layout(rows.len(), visible);
        self.hits.add_scroller(Scroller {
            grid: false,
            id,
            first,
            rows: visible,
            len: rows.len(),
            cols: 1,
            pitch: row_h,
        });
        let x = rest.x + t.m.margin;
        let w = rest.w - 2 * t.m.margin - t.m.scrollbar_w;
        let top = if alone {
            rest.y + (rest.h - visible as i32 * row_h) / 2
        } else {
            rest.y
        };
        for (i, row) in rows.iter().enumerate().skip(first).take(visible) {
            let r = Rect::new(x, top + (i - first) as i32 * row_h, w, row_h);
            let selected = i == list.selected();
            self.hit(
                r,
                Target::Row {
                    list: id,
                    i,
                    at: list.selected(),
                },
            );
            let (icon, tint) = if row.marked {
                if !selected {
                    widgets::marked_row(self.c, t, r);
                }
                ("check", t.c.accent)
            } else if row.dim {
                (row.icon, t.c.muted)
            } else if row.danger {
                (row.icon, t.c.critical)
            } else {
                (row.icon, t.c.icon_tint(row.icon))
            };
            if let Some(why) = row.off {
                widgets::disabled_row(self.c, t, r, row.icon, row.label, why);
                continue;
            }
            let trailing = match row.trail {
                _ if row.armed => Trailing::Armed,
                Trail::None | Trail::Check(false) => Trailing::None,
                Trail::Link(None) => Trailing::Chevron,
                Trail::Link(Some(v)) => Trailing::ValueChevron(v),
                Trail::Info(v) => Trailing::Value(v),
                Trail::Toggle(on) => Trailing::Toggle(on),
                Trail::Choice(v) => Trailing::Choice(v),
                Trail::Level(p) => Trailing::Level(p),
                Trail::Check(true) => Trailing::Check,
                Trail::Tag(w, tone) => Trailing::Tag(w, tone),
                Trail::Signal(level, secure) => Trailing::Signal { level, secure },
            };
            let w_row = widgets::Row {
                icon: (!icon.is_empty() || row.blank).then_some(icon),
                tint,
                label: row.label,
                trailing,
            };
            let slide = self.slide;
            match row.note {
                Some(note) => widgets::note_row(self.c, t, r, &w_row, note, selected, slide),
                None if row.plain => widgets::plain_row(self.c, t, r, &w_row, selected, slide),
                None => widgets::list_row(self.c, t, r, &w_row, selected, slide),
            }
        }
        let track = Rect::new(x, top, w, visible as i32 * row_h);
        widgets::scrollbar(self.c, t, track, first, visible, rows.len());
        self.y = top + visible.min(rows.len()) as i32 * row_h + t.m.margin_v;
    }

    /// Small text wrapped to the width, from `scroll`'s line to the bottom,
    /// with a scrollbar when there is more. Up and Down scroll it through
    /// [`Scroll::key`].
    pub fn scroll_text(&mut self, scroll: &Scroll, s: &str) {
        let t = self.t;
        let (x, w) = self.inner();
        let w = w - t.m.scrollbar_w;
        let h = t.m.line_h;
        let r = self.rest();
        let lines = wrap(t.f.small, s, w);
        let visible = (r.h / h).max(1) as usize;
        let first = scroll.layout(lines.len(), visible);
        for (i, l) in lines.iter().skip(first).take(visible).enumerate() {
            let lr = Rect::new(x, r.y + i as i32 * h, w, h);
            widgets::text_in(self.c, t.f.small, lr, l, t.c.fg);
        }
        let track = Rect::new(x, r.y, w, visible as i32 * h);
        widgets::scrollbar(self.c, t, track, first, visible, lines.len());
        self.y = r.bottom();
    }

    /// Apps as home's list draws them: a picture, a name, a line under it
    /// and a tag on the right, with `list`'s selection. Fills the rest.
    pub fn apps(&mut self, list: &List, items: &[widgets::AppItem]) {
        let t = self.t;
        let rest = if self.y == self.area.y + t.m.margin_v {
            self.area
        } else {
            self.rest()
        };
        let row_h = t.m.app_row_h;
        let visible = (rest.h / row_h).max(1) as usize;
        let id = self.hits.next_list();
        if let Some(f) = self.hits.take_scroll(false, id) {
            list.scroll_to(f);
        }
        let first = list.layout(items.len(), visible);
        self.hits.add_scroller(Scroller {
            grid: false,
            id,
            first,
            rows: visible,
            len: items.len(),
            cols: 1,
            pitch: row_h,
        });
        let x = rest.x + t.m.margin;
        let w = rest.w - 2 * t.m.margin - t.m.scrollbar_w;
        let top = rest.y + (rest.h - visible as i32 * row_h) / 2;
        for (i, item) in items.iter().enumerate().skip(first).take(visible) {
            let r = Rect::new(x, top + (i - first) as i32 * row_h, w, row_h);
            self.hit(
                r,
                Target::Row {
                    list: id,
                    i,
                    at: list.selected(),
                },
            );
            widgets::app_row(self.c, t, r, item, i == list.selected(), self.slide);
        }
        let track = Rect::new(x, top, w, visible as i32 * row_h);
        widgets::scrollbar(self.c, t, track, first, visible, items.len());
        self.y = rest.bottom();
    }

    /// Tiles, as home's grid: a badge and a name each, `t.m.cols` to a row,
    /// as many rows as fit. The selection is framed.
    pub fn tiles(&mut self, grid: &crate::list::Grid, items: &[widgets::AppItem]) {
        let t = self.t;
        let rest = if self.y == self.area.y + t.m.margin_v {
            self.area
        } else {
            self.rest()
        };
        let area = Rect::new(
            rest.x + t.m.margin,
            rest.y + t.m.grid_v,
            rest.w - 2 * t.m.margin - t.m.scrollbar_w,
            rest.h - 2 * t.m.grid_v,
        );
        let cols = t.m.cols.max(1) as usize;
        let rows = t.m.rows.max(1) as usize;
        let tile_w = (area.w - (cols as i32 - 1) * t.m.gap) / cols as i32;
        let tile_h = (area.h - (rows as i32 - 1) * t.m.gap) / rows as i32;
        let id = self.hits.next_grid();
        if let Some(f) = self.hits.take_scroll(true, id) {
            grid.scroll_to(f);
        }
        let first = grid.layout(items.len(), cols, rows);
        self.hits.add_scroller(Scroller {
            grid: true,
            id,
            first: first / cols,
            rows,
            len: items.len().div_ceil(cols),
            cols,
            pitch: tile_h + t.m.gap,
        });
        for (i, item) in items.iter().enumerate().skip(first).take(cols * rows) {
            let k = i - first;
            let r = Rect::new(
                area.x + (k % cols) as i32 * (tile_w + t.m.gap),
                area.y + (k / cols) as i32 * (tile_h + t.m.gap),
                tile_w,
                tile_h,
            );
            self.hit(
                r,
                Target::Cell {
                    grid: id,
                    i,
                    at: grid.selected(),
                },
            );
            widgets::tile(self.c, t, r, item, i == grid.selected());
        }
        let total_rows = items.len().div_ceil(cols);
        let track = Rect::new(area.x, area.y, area.w + t.m.scrollbar_w, area.h);
        widgets::scrollbar(self.c, t, track, first / cols, rows, total_rows);
        self.y = rest.bottom();
    }

    /// A grid of pictures, as the camera's gallery and Media's folders:
    /// as many [`Tiles`](crate::Tiles) as fit, `metrics.thumb_w` by
    /// `thumb_h`, the selection ringed and a scrollbar when there are more.
    /// `tile` says what each one on screen shows. A pointer press on one
    /// selects it, as the arrows would, and the release opens it (Enter).
    /// Fills the rest.
    pub fn pictures<'p>(
        &mut self,
        tiles: &crate::Tiles,
        mut tile: impl FnMut(usize) -> crate::media::Thumb<'p>,
    ) {
        let t = self.t;
        let rest = if self.y == self.area.y + t.m.margin_v {
            self.area
        } else {
            self.rest()
        };
        let inner = crate::tiles::inner(&t.m, rest);
        let (cols, rows) = crate::tiles::fit(&t.m, inner);
        let id = self.hits.next_grid();
        if let Some(f) = self.hits.take_scroll(true, id) {
            tiles.scroll_to(f);
        }
        tiles.fit(cols, rows);
        self.hits.add_scroller(Scroller {
            grid: true,
            id,
            first: tiles.window().0 / tiles.cols(),
            rows: tiles.rows(),
            len: tiles.len().div_ceil(tiles.cols()),
            cols: tiles.cols(),
            pitch: t.m.thumb_h + t.m.tile_gap,
        });
        let mut drawn = Rect::new(0, 0, 0, 0);
        let size = (t.m.thumb_w, t.m.thumb_h);
        for (i, r) in tiles.layout(inner, size, t.m.tile_gap) {
            let at = tiles.at();
            tile(i).draw(self.c, t, r, i == at);
            self.hit(r, Target::Cell { grid: id, i, at });
            drawn = drawn.union(&r);
        }
        let (first, n) = tiles.window();
        widgets::scrollbar(self.c, t, drawn, first, n, tiles.len());
        self.y = rest.bottom();
    }

    /// A picture on the whole screen with its marks, as [`Viewer`]
    /// gives them. For a page whose bars leave it the whole screen.
    ///
    /// [`Viewer`]: crate::media::Viewer
    pub fn viewer(&mut self, v: &crate::media::Viewer) {
        v.draw(self);
        self.y = self.area.bottom();
    }

    /// A QR code for a phone camera on the left, as large as the rest
    /// allows, and labelled values beside it for when there is no camera.
    pub fn qr(&mut self, text: &str, lines: &[(&str, &str)]) {
        let r = self.rest();
        if !widgets::qr_card(self.c, self.t, r, text, lines) {
            self.note("Too long for a QR code");
            return;
        }
        self.y = r.bottom();
    }

    /// A text field, with its caret when `focused`.
    pub fn field(&mut self, field: &TextField, placeholder: &str, focused: bool) {
        let (x, w) = self.inner();
        let r = Rect::new(x - 3, self.y, w + 6, self.t.m.field_h);
        widgets::text_field(
            self.c,
            self.t,
            r,
            field.text(),
            field.is_masked(),
            focused.then(|| field.caret()),
            placeholder,
        );
        self.y += self.t.m.field_h + self.t.m.field_gap;
    }

    /// A text of many lines, over what is left of the page, scrolled so its
    /// caret shows.
    pub fn text_area(&mut self, area: &crate::TextArea, placeholder: &str) {
        let (x, w) = self.inner();
        let r = self.rest();
        let r = Rect::new(x, self.y, w, r.bottom() - self.y);
        area.draw(self.c, self.t, r, placeholder);
        self.y = r.bottom();
    }

    /// Every field of a form, label above and error below, the focused one
    /// with a caret.
    pub fn form(&mut self, form: &Form) {
        let t = self.t;
        let (x, w) = self.inner();
        for f in form.fields() {
            let r = Rect::new(x - 3, self.y, w + 6, 0);
            self.y += widgets::form_field(self.c, t, r, &f) + t.m.field_gap;
        }
    }
}

/// Marks a printed key at `r`, its pills from `r.x` and maybe a label
/// after, within `clip`: the whole as the key it names, or each pill as
/// its own key when all do. All or none: in `Fn h` the h alone is another
/// key. A bar draws keys outside the page, so this takes the map, not a
/// [`Ui`].
pub(crate) fn mark_key(hits: &mut HitMap, t: &Theme, r: Rect, clip: Rect, key: &str) {
    if let Some(code) = crate::command::printed(key) {
        return hits.add(r.intersect(&clip), Target::Key(code));
    }
    let pills = key.split(' ').filter(|p| !p.is_empty());
    if !pills.clone().all(|p| crate::command::printed(p).is_some()) {
        return;
    }
    let mut px = r.x;
    for p in pills {
        let pw = widgets::pills_w(t, p);
        if let Some(code) = crate::command::printed(p) {
            let pill = Rect::new(px, r.y, pw, t.m.pill_h);
            hits.add(pill.intersect(&r).intersect(&clip), Target::Key(code));
        }
        px += pw + widgets::PILL_GAP;
    }
}

/// How wide a part of [`Ui::columns`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Size {
    /// This many pixels.
    Px(i32),
    /// A share of what the fixed parts leave: two `Share(1)` halve it.
    Share(u16),
}

fn hints<'a>(keys: &[KeyHint<'a>]) -> Vec<widgets::Hint<'a>> {
    keys.iter()
        .map(|k| widgets::Hint {
            key: k.key,
            label: k.label,
        })
        .collect()
}

/// What [`Ui::header`] shows: a title, and what else is given.
///
/// ```
/// use gh0st_app::prelude::*;
///
/// let keys = [KeyHint::new("Enter", "install")];
/// let tags = [("Network", Tone::Info)];
/// let h = Header::new("AcidZero")
///     .meta("0.2.0 \u{b7} 58 kB")
///     .tag("Update", Tone::Info)
///     .keys(&keys)
///     .tags(&tags);
/// # let _ = h;
/// ```
pub struct Header<'a> {
    title: &'a str,
    picture: Option<Visual<'a>>,
    meta: &'a str,
    tag: Option<(&'a str, Tone)>,
    keys: &'a [KeyHint<'a>],
    tags: &'a [(&'a str, Tone)],
}

impl<'a> Header<'a> {
    pub fn new(title: &'a str) -> Header<'a> {
        Header {
            title,
            picture: None,
            meta: "",
            tag: None,
            keys: &[],
            tags: &[],
        }
    }

    /// A badge on the left, an app's: the title and the meta line sit
    /// beside it.
    pub fn picture(mut self, v: Visual<'a>) -> Header<'a> {
        self.picture = Some(v);
        self
    }

    /// A line under the title in Caption: who made it, a version, a size.
    pub fn meta(mut self, s: &'a str) -> Header<'a> {
        self.meta = s;
        self
    }

    /// A word in a tone on the title's right: "Installed".
    pub fn tag(mut self, word: &'a str, tone: Tone) -> Header<'a> {
        self.tag = Some((word, tone));
        self
    }

    /// Keys on the title's right, and what they do.
    pub fn keys(mut self, keys: &'a [KeyHint<'a>]) -> Header<'a> {
        self.keys = keys;
        self
    }

    /// Words in tones in a row under it, as many as fit: what an app may
    /// do, the risks first.
    pub fn tags(mut self, tags: &'a [(&'a str, Tone)]) -> Header<'a> {
        self.tags = tags;
        self
    }
}

/// A key and what it does, for [`Ui::keys`].
#[derive(Clone, Copy, Debug)]
pub struct KeyHint<'a> {
    pub key: &'a str,
    pub label: &'a str,
    pub command: Option<u32>,
}

impl<'a> KeyHint<'a> {
    pub fn new(key: &'a str, label: &'a str) -> KeyHint<'a> {
        KeyHint {
            key,
            label,
            command: None,
        }
    }

    /// A pointer press on it runs command `id`.
    pub fn runs(self, id: u32) -> KeyHint<'a> {
        KeyHint {
            command: Some(id),
            ..self
        }
    }
}
