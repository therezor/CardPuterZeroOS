//! Text. The faces are baked by `build.rs` into 4-bit coverage tables. A glyph
//! the tables lack (CJK, mostly) is drawn from an outline font loaded the first
//! time one appears, with a small bounded cache. Emoji are pictures
//! (`emoji.rs`).

use crate::canvas::{Canvas, Mask4};
use crate::color::Color;
use crate::emoji::{self, Part, Picture, Unit, units};
use crate::geom::Rect;

#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct Glyph {
    pub cp: u32,
    pub w: u8,
    pub h: u8,
    pub left: i8,
    pub top: i8,
    /// Advance in 1/64 px.
    pub adv: u16,
    /// Nibble offset into `BakedFont::bits`.
    pub off: u32,
}

const fn g(cp: u32, w: u32, h: u32, left: i32, top: i32, adv: u32, off: u32) -> Glyph {
    Glyph {
        cp,
        w: w as u8,
        h: h as u8,
        left: left as i8,
        top: top as i8,
        adv: adv as u16,
        off,
    }
}

#[non_exhaustive]
pub struct BakedFont {
    pub ascent: i32,
    pub descent: i32,
    pub line: i32,
    /// The em the face was rasterized at, after x-height snapping.
    pub em: f32,
    pub glyphs: &'static [Glyph],
    pub bits: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/fonts.rs"));

pub type Font = &'static BakedFont;

const ELLIPSIS: char = '\u{2026}';

/// An emoji's side to the em: a little over the capitals, as phones set it.
const EMOJI_EM: f32 = 1.08;

impl BakedFont {
    fn find(&self, cp: u32) -> Option<&Glyph> {
        // ASCII is baked first and complete, so it indexes directly.
        if (0x20..0x7f).contains(&cp) {
            // A face without ASCII, like the icons, falls through.
            if let Some(g) = self.glyphs.get((cp - 0x20) as usize).filter(|g| g.cp == cp) {
                return Some(g);
            }
        }
        self.glyphs
            .binary_search_by_key(&cp, |g| g.cp)
            .ok()
            .map(|i| &self.glyphs[i])
    }

    /// Whether the face has `ch` baked, so drawing it needs no fallback.
    pub fn has(&self, ch: char) -> bool {
        self.find(ch as u32).is_some()
    }

    /// Whether all of `s` draws, with no boxes: baked, from the CJK font or
    /// an emoji's picture, when the device has them. Checking may load both.
    pub fn drawable(&self, s: &str) -> bool {
        let char = |c: char| {
            c.is_whitespace()
                || emoji::unseen(c)
                || self.has(c)
                || fallback::advance(c, self.em).is_some()
                || emoji::picture_of(c).is_some()
        };
        units(s).all(|(_, u)| match u {
            Unit::Char(c) => char(c),
            Unit::Emoji(seq) => {
                let mut all = true;
                emoji::parts(seq, |p| {
                    all &= match p {
                        Part::Picture(_) => true,
                        Part::Char(c) => char(c),
                    }
                });
                all
            }
        })
    }

    /// Advance of one unit in 1/64 px.
    pub(crate) fn advance(&self, u: Unit) -> u32 {
        match u {
            Unit::Char(ch) => self.char_advance(ch),
            Unit::Emoji(seq) => {
                let mut adv = 0;
                emoji::parts(seq, |p| {
                    adv += match p {
                        Part::Picture(_) => picture_advance(self.picture_size()),
                        Part::Char(ch) => self.char_advance(ch),
                    }
                });
                adv
            }
        }
    }

    fn char_advance(&self, ch: char) -> u32 {
        if let Some(g) = self.find(ch as u32) {
            return g.adv as u32;
        }
        if emoji::unseen(ch) {
            return 0;
        }
        fallback::advance(ch, self.em)
            .or_else(|| emoji::picture_of(ch).map(|_| picture_advance(self.picture_size())))
            .unwrap_or(self.tofu_advance())
    }

    /// An emoji's side in px: never taller than the line.
    pub(crate) fn picture_size(&self) -> i32 {
        let side = (self.em * EMOJI_EM).round() as i32;
        side.min(self.ascent - self.descent).max(1)
    }

    fn tofu_advance(&self) -> u32 {
        (self.em * 0.6 * 64.0) as u32
    }

    pub fn measure(&self, s: &str) -> i32 {
        let sum: u32 = units(s).map(|(_, u)| self.advance(u)).sum();
        ((sum + 32) >> 6) as i32
    }

    /// How far `s`'s ink reaches above and below the baseline. Unbaked
    /// chars count as capitals.
    pub fn ink(&self, s: &str) -> (i32, i32) {
        s.chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| match self.find(c as u32) {
                Some(g) => (-(g.top as i32), g.top as i32 + g.h as i32),
                None => (self.cap(), 0),
            })
            .fold((0, 0), |(a, b), (up, down)| (a.max(up), b.max(down)))
    }

    /// Height of capitals, for centring a line in a box.
    pub fn cap(&self) -> i32 {
        self.find('H' as u32)
            .map(|g| -(g.top as i32))
            .unwrap_or(self.ascent)
    }

    /// Draws `s` with its baseline at `y`. Returns the x where the text ends.
    pub fn draw(&self, c: &mut Canvas, x: i32, y: i32, s: &str, color: Color) -> i32 {
        self.draw_sized(c, x, y, s, self.picture_size(), color)
    }

    /// [`draw`](BakedFont::draw), with emoji `side` px wide.
    pub(crate) fn draw_sized(
        &self,
        c: &mut Canvas,
        x: i32,
        y: i32,
        s: &str,
        side: i32,
        color: Color,
    ) -> i32 {
        crate::lint::drawn(self, y, s);
        let mut pen: u32 = 0;
        let at = |pen: u32| x + ((pen + 32) >> 6) as i32;
        for (_, u) in units(s) {
            match u {
                Unit::Char(ch) => pen += self.draw_char(c, at(pen), y, ch, side, color),
                Unit::Emoji(seq) => emoji::parts(seq, |p| {
                    pen += match p {
                        Part::Picture(p) => self.draw_picture(c, at(pen), y, p, side, color),
                        Part::Char(ch) => self.draw_char(c, at(pen), y, ch, side, color),
                    }
                }),
            }
        }
        at(pen)
    }

    /// Centred on the capitals, inside the line.
    fn draw_picture(
        &self,
        c: &mut Canvas,
        x: i32,
        y: i32,
        p: Picture,
        side: i32,
        color: Color,
    ) -> u32 {
        if let Some(img) = p.at(side) {
            let lowest = -self.descent - side;
            let top = y + (-(self.cap() + side) / 2).min(lowest).max(-self.ascent);
            if p.sign {
                c.mask8(x, top, img.w, img.h, &img.alpha, color);
            } else {
                c.image(x, top, &img);
            }
        }
        picture_advance(side)
    }

    fn draw_char(&self, c: &mut Canvas, x: i32, y: i32, ch: char, side: i32, color: Color) -> u32 {
        if let Some(g) = self.find(ch as u32) {
            if g.w > 0 {
                let m = Mask4 {
                    w: g.w as i32,
                    h: g.h as i32,
                    bits: self.bits,
                    off: g.off as usize,
                };
                c.mask4(x + g.left as i32, y + g.top as i32, &m, color);
            }
            return g.adv as u32;
        }
        if emoji::unseen(ch) {
            return 0;
        }
        if let Some(adv) = fallback::draw(c, x, y, ch, self.em, color) {
            return adv;
        }
        if let Some(p) = emoji::picture_of(ch) {
            return self.draw_picture(c, x, y, p, side, color);
        }
        let w = ((self.tofu_advance() >> 6) as i32 - 2).max(3);
        let h = self.cap();
        c.stroke_round_rect(crate::geom::Rect::new(x + 1, y - h, w, h), 0, color);
        self.tofu_advance()
    }

    /// Breaks `s` at spaces into lines no wider than `w`. A word wider than
    /// `w` keeps a line of its own.
    pub fn wrap(&self, s: &str, w: i32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in s.split(' ') {
            let next = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if self.measure(&next) > w && !line.is_empty() {
                lines.push(std::mem::replace(&mut line, word.to_string()));
            } else {
                line = next;
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }

    /// Breaks `s` anywhere into lines no wider than `w`, for text with no
    /// spaces to break at, such as a password. Always at least one line.
    pub fn wrap_chars(&self, s: &str, w: i32) -> Vec<String> {
        let max = (w.max(0) as u32) << 6;
        let mut lines = Vec::new();
        let (mut line, mut pen) = (String::new(), 0);
        for (_, u) in units(s) {
            let a = self.advance(u);
            if pen + a > max && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                pen = 0;
            }
            match u {
                Unit::Char(ch) => line.push(ch),
                Unit::Emoji(seq) => line.push_str(seq),
            }
            pen += a;
        }
        lines.push(line);
        lines
    }

    /// `s` in a box `max` px wide from `x`, slid `dx` px left and cut at
    /// both edges, as a long label shows its end. At `dx` 0 it is
    /// [`draw_elided`](BakedFont::draw_elided).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_slid(
        &self,
        c: &mut Canvas,
        x: i32,
        y: i32,
        s: &str,
        max: i32,
        dx: i32,
        color: Color,
    ) -> i32 {
        if dx <= 0 {
            return self.draw_elided(c, x, y, s, max, color);
        }
        let clip = c.clip();
        c.set_clip(Rect::new(x, clip.y, max, clip.h).intersect(&clip));
        self.draw(c, x - dx, y, s, color);
        c.set_clip(clip);
        x + max
    }

    /// Draws `s` cut to `max` px wide, ending in an ellipsis when cut.
    pub fn draw_elided(
        &self,
        c: &mut Canvas,
        x: i32,
        y: i32,
        s: &str,
        max: i32,
        color: Color,
    ) -> i32 {
        if self.measure(s) <= max {
            return self.draw(c, x, y, s, color);
        }
        let limit = ((max.max(0) as u32) << 6).saturating_sub(self.char_advance(ELLIPSIS));
        let mut pen = 0;
        let mut end = 0;
        for (i, u) in units(s) {
            let a = self.advance(u);
            if pen + a > limit {
                break;
            }
            pen += a;
            end = i + u.len();
        }
        let x = self.draw(c, x, y, s[..end].trim_end(), color);
        self.draw(c, x, y, "\u{2026}", color)
    }
}

/// One px clear after it.
fn picture_advance(side: i32) -> u32 {
    (side as u32 + 1) * 64
}

#[cfg(feature = "cjk")]
pub(crate) mod fallback {
    use super::*;
    use ab_glyph::{Font as _, FontRef, PxScale, ScaleFont, point};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    const CACHE_MAX: usize = 256;
    const CANDIDATES: &[&str] = &[
        "/usr/share/APPLaunch/share/font/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    ];

    struct Outline {
        w: i32,
        h: i32,
        left: i32,
        top: i32,
        adv: u32,
        alpha: Vec<u8>,
    }

    #[derive(Default)]
    struct State {
        tried: bool,
        font: Option<FontRef<'static>>,
        cache: HashMap<(char, u32), Rc<Outline>>,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    fn glyph(ch: char, em: f32) -> Option<Rc<Outline>> {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let key = (ch, (em * 10.0) as u32);
            if let Some(o) = s.cache.get(&key) {
                return Some(o.clone());
            }
            if !s.tried {
                s.tried = true;
                s.font = load();
            }
            let font = s.font.as_ref()?;
            let id = font.glyph_id(ch);
            if id.0 == 0 {
                return None;
            }
            let upem = font.units_per_em().unwrap_or(1000.0);
            let scale = PxScale::from(em * font.height_unscaled() / upem);
            let adv = (font.as_scaled(scale).h_advance(id) * 64.0).round() as u32;
            let o = match font.outline_glyph(id.with_scale_and_position(scale, point(0.0, 0.0))) {
                Some(ol) => {
                    let b = ol.px_bounds();
                    let (w, h) = (b.width() as i32, b.height() as i32);
                    let mut alpha = vec![0u8; (w * h) as usize];
                    ol.draw(|x, y, c| {
                        alpha[(y as i32 * w + x as i32) as usize] = (c.min(1.0) * 255.0) as u8
                    });
                    Outline {
                        w,
                        h,
                        left: b.min.x as i32,
                        top: b.min.y as i32,
                        adv,
                        alpha,
                    }
                }
                None => Outline {
                    w: 0,
                    h: 0,
                    left: 0,
                    top: 0,
                    adv,
                    alpha: Vec::new(),
                },
            };
            if s.cache.len() >= CACHE_MAX {
                s.cache.clear();
            }
            let o = Rc::new(o);
            s.cache.insert(key, o.clone());
            Some(o)
        })
    }

    /// Maps the font file rather than reading it: a CJK face is 19 MB, and only
    /// the pages for the glyphs in use are ever read.
    fn load() -> Option<FontRef<'static>> {
        let env = std::env::var("GH0ST_CJK_FONT").ok();
        let path = env
            .iter()
            .map(String::as_str)
            .chain(CANDIDATES.iter().copied())
            .find(|p| std::path::Path::new(p).exists())?;
        let data = map(path)?;
        FontRef::try_from_slice_and_index(data, 0).ok()
    }

    pub(crate) fn map(path: &str) -> Option<&'static [u8]> {
        use std::os::fd::AsRawFd;
        let f = std::fs::File::open(path).ok()?;
        let len = f.metadata().ok()?.len() as usize;
        // SAFETY: a read-only private mapping of a whole regular file. It is
        // never unmapped, so the slice lives for the rest of the process.
        unsafe {
            let p = libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                f.as_raw_fd(),
                0,
            );
            if p == libc::MAP_FAILED {
                return None;
            }
            Some(std::slice::from_raw_parts(p as *const u8, len))
        }
    }

    pub fn advance(ch: char, em: f32) -> Option<u32> {
        glyph(ch, em).map(|o| o.adv)
    }

    pub fn draw(c: &mut Canvas, x: i32, y: i32, ch: char, em: f32, color: Color) -> Option<u32> {
        let o = glyph(ch, em)?;
        if o.w > 0 {
            c.mask8(x + o.left, y + o.top, o.w, o.h, &o.alpha, color);
        }
        Some(o.adv)
    }
}

#[cfg(not(feature = "cjk"))]
mod fallback {
    use super::*;
    pub fn advance(_: char, _: f32) -> Option<u32> {
        None
    }
    pub fn draw(_: &mut Canvas, _: i32, _: i32, _: char, _: f32, _: Color) -> Option<u32> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_is_complete_and_indexes_directly() {
        for f in [&SANS_15, &SANS_17_BOLD, &MONO_12] {
            for cp in 0x20..0x7f {
                assert_eq!(f.glyphs[(cp - 0x20) as usize].cp, cp);
            }
        }
    }

    #[test]
    fn mono_cells_are_seven_px_wide() {
        assert_eq!(MONO_12.measure("abcdefghij"), 70);
    }

    #[test]
    fn elided_text_fits_its_box() {
        let mut c = Canvas::new(200, 20);
        let end = SANS_15.draw_elided(&mut c, 0, 14, "A rather long application name", 60, 0xffff);
        assert!(end <= 60, "{end}");
    }

    #[test]
    fn wrap_chars_breaks_anywhere() {
        assert_eq!(MONO_12.wrap_chars("abcdefghij", 28), ["abcd", "efgh", "ij"]);
        assert_eq!(MONO_12.wrap_chars("", 28), [""]);
    }

    /// The colours `s` leaves on a black canvas when drawn in `ink`.
    #[cfg(feature = "cjk")]
    fn colours(s: &str, ink: Color) -> std::collections::BTreeSet<Color> {
        let mut c = Canvas::new(80, 30);
        SANS_17.draw(&mut c, 4, 20, s, ink);
        c.pixels().iter().copied().filter(|p| *p != 0).collect()
    }

    #[cfg(feature = "cjk")]
    #[test]
    fn an_emoji_is_a_picture_and_a_sign_takes_the_text_colour() {
        const RED: Color = 0xf800;
        const BLUE: Color = 0x001f;
        assert!(SANS_17.drawable("\u{1f600} \u{1f44d}\u{1f3fd}"));
        let smile = colours("\u{1f600}", RED);
        assert!(!smile.is_empty());
        assert_eq!(smile, colours("\u{1f600}", BLUE), "its own colours");
        // A tick, asked for as a picture: every pixel is a shade of the text.
        let tick = colours("\u{2714}\u{fe0f}", RED);
        assert!(
            !tick.is_empty() && tick.iter().all(|p| p & !RED == 0),
            "{tick:x?}"
        );
    }

    #[cfg(feature = "cjk")]
    #[test]
    fn an_emoji_is_as_wide_as_one_and_never_cut() {
        let f = &SANS_15;
        let one = f.measure("\u{1f600}");
        let flag = "\u{1f1fa}\u{1f1e6}";
        for s in [
            flag,
            "\u{1f44d}\u{1f3fd}",
            "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
        ] {
            assert_eq!(f.measure(s), one, "{s}");
        }
        let flags = flag.repeat(6);
        assert!(
            f.wrap_chars(&flags, 3 * one)
                .iter()
                .all(|l| l.chars().count() % 2 == 0)
        );
        for w in 20..120 {
            let lines = crate::text::fold(f, &flags, w);
            assert_eq!(lines.concat(), flags);
            assert!(
                lines.iter().all(|l| l.chars().count() % 2 == 0),
                "{lines:?}"
            );
        }
    }

    #[test]
    fn cyrillic_is_baked() {
        assert!(SANS_17.find('Ж' as u32).is_some());
        assert!(SANS_17.find('ї' as u32).is_some());
    }
}
