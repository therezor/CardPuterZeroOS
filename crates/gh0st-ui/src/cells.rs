//! A monospaced face set in a grid of cells: the editor's text and the
//! terminal's. One metric for both, so a cell is the same size, its
//! baseline in the same place, and a point maps to the same cell.

use crate::canvas::Canvas;
use crate::color::Color;
use crate::font::Font;
use crate::geom::Rect;
use crate::theme::{TERM_TERMINUS, TermFace};

/// A face and the cell it sets in.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub struct CellGrid {
    pub font: Font,
    /// None: a bold is struck from the regular glyph.
    pub bold: Option<Font>,
    /// Nerd Font icons, two cells wide.
    pub icons: Font,
    /// A cell's width and height, in px.
    pub cw: i32,
    pub ch: i32,
    /// The baseline, down from a cell's top.
    pub base: i32,
}

impl CellGrid {
    pub fn of(face: &TermFace) -> CellGrid {
        let font = face.regular;
        let ch = font.line.max(1);
        CellGrid {
            font,
            bold: face.bold,
            icons: face.icons,
            cw: font.measure("M").max(1),
            ch,
            base: font.ascent + (ch - font.ascent + font.descent) / 2,
        }
    }

    /// Text size `i` of Terminus, the face both set in. Past the largest,
    /// the largest.
    pub fn sized(i: usize) -> CellGrid {
        CellGrid::of(&TERM_TERMINUS[i.min(TERM_TERMINUS.len() - 1)])
    }

    /// The bold, or the regular face where none is baked.
    pub fn bold_or_regular(&self) -> Font {
        self.bold.unwrap_or(self.font)
    }

    /// Draws `s`, what `cell` holds, in `font`: this grid's regular or bold.
    /// `cell` is one cell or a wide char's two. Nothing leaves it, and an
    /// emoji is scaled to fit.
    pub fn draw_in(&self, c: &mut Canvas, font: Font, cell: Rect, s: &str, color: Color) {
        let old = c.set_clip(c.clip().intersect(&cell));
        let side = font.picture_size().min(cell.w);
        font.draw_sized(c, cell.x, cell.y + self.base, s, side, color);
        c.set_clip(old);
    }

    /// Whole cells across `w` px and down `h` px, at least one each.
    pub fn fit(&self, w: i32, h: i32) -> (usize, usize) {
        ((w / self.cw).max(1) as usize, (h / self.ch).max(1) as usize)
    }

    /// The cell at `col`, `row` of a grid whose first cell's top left is
    /// `(x, y)`.
    pub fn cell(&self, x: i32, y: i32, col: usize, row: usize) -> Rect {
        Rect::new(
            x + col as i32 * self.cw,
            y + row as i32 * self.ch,
            self.cw,
            self.ch,
        )
    }

    /// The cell under the point `(px, py)` of a grid whose first cell's
    /// top left is `(x, y)`: column and row. A point left of or above the
    /// grid is in its first column or row.
    pub fn at(&self, x: i32, y: i32, px: i32, py: i32) -> (usize, usize) {
        (
            ((px - x).max(0) / self.cw) as usize,
            ((py - y).max(0) / self.ch) as usize,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_maps_to_the_cell_drawn_there() {
        let g = CellGrid::sized(0);
        assert_eq!((g.cw, g.ch), (6, 12), "Terminus 12, the default");
        assert_eq!(g.fit(320, 132), (53, 11));
        assert_eq!(g.fit(3, 3), (1, 1));
        let r = g.cell(10, 20, 4, 2);
        assert_eq!(g.at(10, 20, r.x, r.y), (4, 2));
        assert_eq!(g.at(10, 20, r.right() - 1, r.bottom() - 1), (4, 2));
        assert_eq!(g.at(10, 20, 0, 0), (0, 0));
        assert!(CellGrid::sized(99).cw >= g.cw);
    }

    #[cfg(feature = "cjk")]
    #[test]
    fn an_emoji_fits_its_cells_whole_at_every_size() {
        for i in 0..TERM_TERMINUS.len() {
            let g = CellGrid::sized(i);
            for (s, w) in [("\u{1f600}", 2 * g.cw), ("\u{2764}\u{fe0f}", g.cw)] {
                let cell = Rect::new(40, 40, w, g.ch);
                let ink = |clipped: bool| {
                    let mut c = Canvas::new(120, 120);
                    if clipped {
                        g.draw_in(&mut c, g.font, cell, s, 0xffff);
                    } else {
                        let side = g.font.picture_size().min(w);
                        g.font
                            .draw_sized(&mut c, cell.x, cell.y + g.base, s, side, 0xffff);
                    }
                    c.pixels().iter().filter(|p| **p != 0).count()
                };
                assert!(ink(true) > 0);
                assert_eq!(ink(true), ink(false), "{s} cut at size {i}");
            }
        }
    }
}
