//! Text. The faces are baked by `build.rs` into 4-bit coverage tables. A glyph
//! the tables lack (CJK and emoji) is drawn from an outline font loaded the
//! first time one appears, with a small bounded cache.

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

fn ignorable(ch: char) -> bool {
    matches!(
        ch,
        '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{2060}' | '\u{fe0e}' | '\u{fe0f}'
    )
}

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
        s.chars().all(|c| {
            c.is_whitespace()
                || ignorable(c)
                || self.has(c)
                || fallback::advance(c, self.em).is_some()
        })
    }

    /// Advance of one char in 1/64 px.
    pub(crate) fn advance(&self, ch: char) -> u32 {
        if ignorable(ch) {
            return 0;
        }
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
        crate::lint::drawn(self, y, s);
        let mut pen: u32 = 0;
        for ch in s.chars() {
            let px = x + ((pen + 32) >> 6) as i32;
            pen += self.draw_char(c, px, y, ch, color);
        }
        x + ((pen + 32) >> 6) as i32
    }

    fn draw_char(&self, c: &mut Canvas, x: i32, y: i32, ch: char, color: Color) -> u32 {
        if ignorable(ch) {
            return 0;
        }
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

#[cfg(feature = "cjk")]
mod fallback {
    use super::*;
    use ab_glyph::{Font as _, FontRef, PxScale, ScaleFont, point};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    const CACHE_MAX: usize = 256;
    const PACK_MAGIC: &[u8; 8] = b"GH0STEMJ";
    const PACK_CANDIDATES: &[&str] = &["/usr/share/APPLaunch/share/emoji/twemoji.pack"];
    const EMOJI_CANDIDATES: &[&str] = &[
        "/usr/share/APPLaunch/share/font/NotoEmoji.ttf",
        "/usr/share/fonts/truetype/gh0st/NotoEmoji.ttf",
    ];
    const CJK_CANDIDATES: &[&str] = &[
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
        fonts: Vec<FontRef<'static>>,
        pack: Option<&'static [u8]>,
        cache: HashMap<(char, u32), Rc<Outline>>,
        color_cache: HashMap<(u32, u32), Option<Rc<crate::image::Image>>>,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    fn ensure_loaded(s: &mut State) {
        if !s.tried {
            s.tried = true;
            s.fonts = load();
            s.pack = load_pack();
        }
    }

    fn glyph(ch: char, em: f32) -> Option<Rc<Outline>> {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let key = (ch, (em * 10.0) as u32);
            if let Some(o) = s.cache.get(&key) {
                return Some(o.clone());
            }
            ensure_loaded(&mut s);
            let mut made = None;
            for font in &s.fonts {
                let id = font.glyph_id(ch);
                if id.0 == 0 {
                    continue;
                }
                let upem = font.units_per_em().unwrap_or(1000.0);
                let scale = PxScale::from(em * font.height_unscaled() / upem);
                let adv = (font.as_scaled(scale).h_advance(id) * 64.0).round() as u32;
                let o = match font.outline_glyph(id.with_scale_and_position(scale, point(0.0, 0.0)))
                {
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
                made = Some(o);
                break;
            }
            let o = made?;
            if s.cache.len() >= CACHE_MAX {
                s.cache.clear();
            }
            let o = Rc::new(o);
            s.cache.insert(key, o.clone());
            Some(o)
        })
    }

    /// Maps the font files rather than reading them: a CJK face is 19 MB, and
    /// only the pages for the glyphs in use are ever read.
    fn load() -> Vec<FontRef<'static>> {
        let mut paths = Vec::new();
        if let Ok(p) = std::env::var("GH0ST_EMOJI_FONT") {
            paths.push(p);
        }
        paths.extend(EMOJI_CANDIDATES.iter().map(|p| (*p).to_string()));
        #[cfg(debug_assertions)]
        paths.push(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/fonts/NotoEmoji.ttf"
            )
            .to_string(),
        );
        if let Ok(p) = std::env::var("GH0ST_CJK_FONT") {
            paths.push(p);
        }
        paths.extend(CJK_CANDIDATES.iter().map(|p| (*p).to_string()));
        let mut out = Vec::new();
        let mut seen = Vec::new();
        for path in paths {
            if seen.contains(&path) {
                continue;
            }
            seen.push(path.clone());
            let Some(data) = map(&path) else {
                continue;
            };
            if let Ok(font) = FontRef::try_from_slice_and_index(data, 0) {
                out.push(font);
            }
        }
        out
    }

    fn load_pack() -> Option<&'static [u8]> {
        let mut paths = Vec::new();
        if let Ok(p) = std::env::var("GH0ST_EMOJI_PACK") {
            paths.push(p);
        }
        paths.extend(PACK_CANDIDATES.iter().map(|p| (*p).to_string()));
        #[cfg(debug_assertions)]
        paths.push(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/emoji/twemoji.pack"
            )
            .to_string(),
        );
        for path in paths {
            let Some(data) = map(&path) else {
                continue;
            };
            if data.get(..8) != Some(PACK_MAGIC) || data.len() < 12 {
                continue;
            }
            let count = u32::from_le_bytes(data.get(8..12)?.try_into().ok()?) as usize;
            if count > 100_000 || 12 + count * 12 > data.len() {
                continue;
            }
            return Some(data);
        }
        None
    }

    fn pack_png(pack: &'static [u8], cp: u32) -> Option<&'static [u8]> {
        let count = u32::from_le_bytes(pack.get(8..12)?.try_into().ok()?) as usize;
        let table = pack.get(12..12 + count * 12)?;
        let (mut lo, mut hi) = (0usize, count);
        while lo < hi {
            let mid = (lo + hi) / 2;
            let row = table.get(mid * 12..mid * 12 + 12)?;
            let key = u32::from_le_bytes(row.get(0..4)?.try_into().ok()?);
            if key == cp {
                let off = u32::from_le_bytes(row.get(4..8)?.try_into().ok()?) as usize;
                let len = u32::from_le_bytes(row.get(8..12)?.try_into().ok()?) as usize;
                return pack.get(off..off.checked_add(len)?);
            }
            if key < cp {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        None
    }

    fn color_glyph(ch: char, em: f32) -> Option<Rc<crate::image::Image>> {
        let size = (em * 1.08).round().clamp(10.0, 64.0) as u32;
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            let key = (ch as u32, size);
            if let Some(got) = s.color_cache.get(&key) {
                return got.clone();
            }
            ensure_loaded(&mut s);
            let made = s
                .pack
                .and_then(|pack| pack_png(pack, ch as u32))
                .and_then(|png| crate::image::Image::from_png(png, size).ok())
                .map(Rc::new);
            if s.color_cache.len() >= CACHE_MAX {
                s.color_cache.clear();
            }
            s.color_cache.insert(key, made.clone());
            made
        })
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
        if let Some(img) = color_glyph(ch, em) {
            return Some((img.w as u32 + 1) * 64);
        }
        glyph(ch, em).map(|o| o.adv)
    }

    pub fn draw(c: &mut Canvas, x: i32, y: i32, ch: char, em: f32, color: Color) -> Option<u32> {
        if let Some(img) = color_glyph(ch, em) {
            let top = 1 - img.h;
            c.image(x, y + top, &img);
            return Some((img.w as u32 + 1) * 64);
        }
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

    #[cfg(feature = "cjk")]
    #[test]
    fn emoji_comes_from_the_color_pack() {
        let f = &SANS_15;
        assert!(f.drawable("😀"));
        assert!(f.measure("😀") > 0);
        assert_eq!(f.advance('\u{fe0f}'), 0);
    }

    #[test]
    fn cyrillic_is_baked() {
        assert!(SANS_17.find('Ж' as u32).is_some());
        assert!(SANS_17.find('ї' as u32).is_some());
    }
}
