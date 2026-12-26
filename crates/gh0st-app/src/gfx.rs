//! Pixels, for pages that draw their own: the canvas, colours, rects, the
//! theme, fonts, text, icons, pictures and the few widgets a page reuses.
//!
//! Each item is named on its own, so SDK v1 promises only what is here.
//! The paths follow `gh0st-ui`, the crate underneath, which the OS's own
//! programs use whole.

pub use gh0st_ui::font::Font;
pub use gh0st_ui::image::Image;
pub use gh0st_ui::{Canvas, Color, Rect, Theme};

/// The RGB565 canvas a page draws on.
pub mod canvas {
    pub use gh0st_ui::canvas::{Backdrop, Canvas, Mask4};
}

/// RGB565 colours and the sums on them.
pub mod color {
    pub use gh0st_ui::color::{
        Color, blend, contrast, hex, luminance, mix, parse_hex, rgb, to_rgb8,
    };
}

/// Rectangles in screen pixels.
pub mod geom {
    pub use gh0st_ui::geom::Rect;
}

/// The baked faces: measure, draw, wrap.
pub mod font {
    pub use gh0st_ui::font::{BakedFont, Font, Glyph};
}

/// The one text wrap the SDK's own text uses.
pub mod text {
    pub use gh0st_ui::text::{wrap, wrap_max};
}

/// The baked icons, by Lucide name.
pub mod icon {
    pub use gh0st_ui::icon::{IconSize, Mask, draw, icon};
}

/// A picture from a PNG, scaled once.
pub mod image {
    pub use gh0st_ui::image::Image;
}

/// The theme a page draws in: palette, metrics and fonts.
pub mod theme {
    pub use gh0st_ui::theme::{
        CARDPUTER, Fonts, Lesson, Metrics, PALETTES, Palette, Syntax, TERM_TERMINUS, TermFace,
        Theme, Tone, parse_palette,
    };
}

/// Monospaced text in cells, as Text and the terminal set it.
pub mod cells {
    pub use gh0st_ui::cells::CellGrid;
}

/// The design system's parts a page draws itself.
pub mod widgets {
    pub use gh0st_ui::widgets::{AppItem, Look, Visual, caret, scrollbar};
}
