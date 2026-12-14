//! Text. The faces are baked by `build.rs` into 4-bit coverage tables. A glyph
//! the tables lack is drawn from the installed CJK faces, with a small
//! bounded cache. The Chinese pixel faces are rasterized at native sizes
//! and, for large text, at integer multiples of those sizes.

use crate::canvas::{Canvas, Mask4};
use crate::color::Color;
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

    /// Whether all of `s` draws as text, not as boxes: baked, or from the
    /// CJK font when the device has one. Checking may load that font.
    pub fn drawable(&self, s: &str) -> bool {
        s.chars()
            .all(|c| c.is_whitespace() || self.has(c) || fallback::advance(c, self.em).is_some())
    }

    /// Advance of one char in 1/64 px.
    fn advance(&self, ch: char) -> u32 {
        match self.find(ch as u32) {
            Some(g) => g.adv as u32,
            None => fallback::advance(ch, self.em).unwrap_or(self.tofu_advance()),
        }
    }

    fn tofu_advance(&self) -> u32 {
        (self.em * 0.6 * 64.0) as u32
    }

    pub fn measure(&self, s: &str) -> i32 {
        let sum: u32 = s.chars().map(|c| self.advance(c)).sum();
        ((sum + 32) >> 6) as i32
    }

    /// How far `s`'s ink reaches above and below the baseline.
    pub fn ink(&self, s: &str) -> (i32, i32) {
        s.chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| match self.find(c as u32) {
                Some(g) => (-(g.top as i32), g.top as i32 + g.h as i32),
                None => fallback::ink(c, self.em).unwrap_or((self.cap(), 0)),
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
        crate::lint::drawn(self, y, s);
        let mut pen: u32 = 0;
        for ch in s.chars() {
            let px = x + ((pen + 32) >> 6) as i32;
            pen += self.draw_char(c, px, y, ch, color);
        }
        x + ((pen + 32) >> 6) as i32
    }

    fn draw_char(&self, c: &mut Canvas, x: i32, y: i32, ch: char, color: Color) -> u32 {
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
        if let Some(adv) = fallback::draw(c, x, y, ch, self.em, color) {
            return adv;
        }
        let w = ((self.tofu_advance() >> 6) as i32 - 2).max(3);
        let h = self.cap();
        c.stroke_round_rect(crate::geom::Rect::new(x + 1, y - h, w, h), 0, color);
        self.tofu_advance()
    }

    /// Breaks `s` at spaces, or between characters in CJK text. A Latin
    /// word wider than `w` keeps a line of its own.
    pub fn wrap(&self, s: &str, w: i32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        if has_cjk(s) {
            let mut width = 0;
            let limit = (w.max(0) as u32) << 6;
            for ch in s.chars() {
                let advance = self.advance(ch);
                if width + advance > limit && !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                    width = 0;
                }
                if !line.is_empty() || !ch.is_whitespace() {
                    line.push(ch);
                    width += advance;
                }
            }
            if !line.is_empty() {
                lines.push(line);
            }
            return lines;
        }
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
        for ch in s.chars() {
            let a = self.advance(ch);
            if pen + a > max && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                pen = 0;
            }
            line.push(ch);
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
        let limit = ((max.max(0) as u32) << 6).saturating_sub(self.advance(ELLIPSIS));
        let mut pen = 0;
        let mut end = 0;
        for (i, ch) in s.char_indices() {
            let a = self.advance(ch);
            if pen + a > limit {
                break;
            }
            pen += a;
            end = i + ch.len_utf8();
        }
        let x = self.draw(c, x, y, s[..end].trim_end(), color);
        self.draw(c, x, y, "\u{2026}", color)
    }
}

/// Text using ideographs, kana or their punctuation can wrap without spaces.
pub fn has_cjk(text: &str) -> bool {
    text.chars().any(is_cjk)
}

fn is_cjk(ch: char) -> bool {
    matches!(ch, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff01}'..='\u{ff60}' | '\u{20000}'..='\u{323af}')
}

#[cfg(feature = "cjk")]
mod fallback {
    use super::*;
    use ab_glyph::{Font as _, FontRef, PxScale, ScaleFont, point};
    use std::cell::{OnceCell, RefCell};
    use std::collections::HashMap;
    use std::rc::Rc;

    const CACHE_MAX: usize = 256;
    const PIXEL_12: &[&str] = &[
        "/usr/share/fonts/truetype/gh0st/ZLabsPixel_12px_M_CN.ttf",
        "/usr/share/fonts/truetype/gh0st/ark-pixel-12px-monospaced-zh_hans.ttf",
    ];
    const PIXEL_16: &[&str] = &["/usr/share/fonts/truetype/gh0st/ZLabsRoundPix_16px_MS_CN.ttf"];
    const CANDIDATES: &[&str] = &[
        "/usr/share/fonts/opentype/gh0st/NotoSansSC-Regular.otf",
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
        pixel_12: OnceCell<Option<FontRef<'static>>>,
        pixel_16: OnceCell<Option<FontRef<'static>>>,
        outline: OnceCell<Option<FontRef<'static>>>,
        cache: HashMap<(char, u32), Rc<Outline>>,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    fn pixel_size(em: f32) -> (bool, f32) {
        if em <= 16.0 {
            return (false, 12.0);
        }
        if em <= 20.0 {
            return (true, 16.0);
        }
        let from_12 = 12.0 * (em / 12.0).round();
        let from_16 = 16.0 * (em / 16.0).round().max(2.0);
        if (from_16 - em).abs() <= (from_12 - em).abs() {
            (true, from_16)
        } else {
            (false, from_12)
        }
    }

    fn glyph(ch: char, em: f32) -> Option<Rc<Outline>> {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let key = (ch, (em * 10.0) as u32);
            if let Some(o) = s.cache.get(&key) {
                return Some(o.clone());
            }
            let (large, pixel_em) = pixel_size(em);
            let pixel = is_cjk(ch)
                .then(|| {
                    if large {
                        s.pixel_16
                            .get_or_init(|| load("GH0ST_PIXEL_FONT_16", PIXEL_16))
                    } else {
                        s.pixel_12
                            .get_or_init(|| load("GH0ST_PIXEL_FONT", PIXEL_12))
                    }
                    .as_ref()
                })
                .flatten();
            let o = if let Some(font) = pixel.filter(|f| f.glyph_id(ch).0 != 0) {
                rasterize(font, ch, pixel_em, None)?
            } else {
                let font = s.outline.get_or_init(|| load("GH0ST_CJK_FONT", CANDIDATES));
                rasterize(font.as_ref()?, ch, em, pixel.map(|_| pixel_em))?
            };
            if s.cache.len() >= CACHE_MAX {
                s.cache.clear();
            }
            let o = Rc::new(o);
            s.cache.insert(key, o.clone());
            Some(o)
        })
    }

    fn rasterize(font: &FontRef<'_>, ch: char, em: f32, cell: Option<f32>) -> Option<Outline> {
        let id = font.glyph_id(ch);
        if id.0 == 0 {
            return None;
        }
        // Fill a missing pixel glyph with an outline of the same nominal
        // size. Leave a pixel around its ink and keep the pixel face's advance.
        let size = cell.map_or(em, |px| px - 1.0);
        let upem = font.units_per_em().unwrap_or(1000.0);
        let scale = PxScale::from(size * font.height_unscaled() / upem);
        let advance = cell.unwrap_or_else(|| font.as_scaled(scale).h_advance(id));
        let adv = (advance * 64.0).round() as u32;
        Some(
            match font.outline_glyph(id.with_scale_and_position(scale, point(0.0, 0.0))) {
                Some(ol) => {
                    let b = ol.px_bounds();
                    let (w, h) = (b.width() as i32, b.height() as i32);
                    let mut alpha = vec![0; (w * h) as usize];
                    ol.draw(|x, y, c| {
                        alpha[(y as i32 * w + x as i32) as usize] = (c.min(1.0) * 255.0) as u8;
                    });
                    Outline {
                        w,
                        h,
                        left: cell.map_or(b.min.x as i32, |px| (px as i32 - w) / 2),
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
            },
        )
    }

    /// Map the face so only the pages used by requested glyphs are read.
    fn load(env: &str, candidates: &[&str]) -> Option<FontRef<'static>> {
        std::env::var(env)
            .ok()
            .iter()
            .map(String::as_str)
            .chain(candidates.iter().copied())
            .find_map(|path| FontRef::try_from_slice_and_index(map(path)?, 0).ok())
    }

    fn map(path: &str) -> Option<&'static [u8]> {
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

    pub fn ink(ch: char, em: f32) -> Option<(i32, i32)> {
        glyph(ch, em).map(|o| (-o.top, o.top + o.h))
    }

    pub fn draw(c: &mut Canvas, x: i32, y: i32, ch: char, em: f32, color: Color) -> Option<u32> {
        let o = glyph(ch, em)?;
        if o.w > 0 {
            c.mask8(x + o.left, y + o.top, o.w, o.h, &o.alpha, color);
        }
        Some(o.adv)
    }

    #[cfg(test)]
    #[test]
    fn missed_han_glyph_fits_the_neighbouring_pixel_glyph() {
        use std::path::Path;

        let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
        let pixel = std::fs::read(fonts.join("ZLabsPixel_12px_M_CN.ttf")).unwrap();
        let fallback = std::fs::read(fonts.join("NotoSansSC-Regular.otf")).unwrap();
        let pixel = FontRef::try_from_slice(&pixel).unwrap();
        let fallback = FontRef::try_from_slice(&fallback).unwrap();
        assert_eq!(pixel.glyph_id('靐').0, 0);
        let a = rasterize(&fallback, '靐', 15.0, Some(12.0)).unwrap();
        let b = rasterize(&pixel, '后', 12.0, None).unwrap();
        assert_eq!(a.adv, b.adv);
        assert!((1..=12).contains(&a.h), "height {}", a.h);
        assert!((1..=12).contains(&a.w), "width {}", a.w);
        assert!(a.left >= 0 && a.left + a.w <= 12);
    }

    #[cfg(test)]
    #[test]
    fn compact_pixel_face_draws_previously_missing_ui_glyphs() {
        let pixel = FontRef::try_from_slice(include_bytes!(
            "../../../assets/fonts/ZLabsPixel_12px_M_CN.ttf"
        ))
        .unwrap();
        for ch in "即执拖斜概滚热然窗警髦".chars() {
            let glyph = rasterize(&pixel, ch, 12.0, None).unwrap();
            assert_eq!(glyph.adv, 12 * 64, "{ch}");
            assert!(glyph.w > 0 && glyph.h > 0, "{ch}");
        }
    }

    #[cfg(test)]
    #[test]
    fn pixel_faces_follow_the_lcd_text_sizes() {
        assert_eq!(pixel_size(TERMINUS_16.em), (false, 12.0));
        assert_eq!(pixel_size(SANS_17.em), (true, 16.0));
        assert_eq!(pixel_size(SANS_26_BOLD.em), (false, 24.0));
    }
}

#[cfg(not(feature = "cjk"))]
mod fallback {
    use super::*;
    pub fn advance(_: char, _: f32) -> Option<u32> {
        None
    }
    pub fn ink(_: char, _: f32) -> Option<(i32, i32)> {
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

    #[test]
    fn cyrillic_is_baked() {
        assert!(SANS_17.find('Ж' as u32).is_some());
        assert!(SANS_17.find('ї' as u32).is_some());
    }
}
