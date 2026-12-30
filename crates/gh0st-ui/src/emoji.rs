//! Emoji in text: where one starts and ends, and its picture. The pictures
//! are Twemoji's, in one file that is mapped the first time an emoji shows
//! (`assets/emoji/README.md`).

use crate::image::Image;
use std::rc::Rc;

/// What text draws at once: a char, or an emoji of one char or more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit<'a> {
    Char(char),
    Emoji(&'a str),
}

impl Unit<'_> {
    pub fn len(&self) -> usize {
        match self {
            Unit::Char(ch) => ch.len_utf8(),
            Unit::Emoji(seq) => seq.len(),
        }
    }
}

/// The units of `s`, each with its byte offset.
pub(crate) fn units(s: &str) -> Units<'_> {
    Units { s, at: 0 }
}

pub(crate) struct Units<'a> {
    s: &'a str,
    at: usize,
}

impl<'a> Iterator for Units<'a> {
    type Item = (usize, Unit<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let at = self.at;
        // Plain text: one byte, and not the digit of a keycap.
        let bytes = self.s.as_bytes();
        let first = *bytes.get(at)?;
        if first < 0x80 && bytes.get(at + 1).is_none_or(|b| *b < 0x80) {
            self.at += 1;
            return Some((at, Unit::Char(first as char)));
        }
        let rest = self.s.get(at..)?;
        let ch = rest.chars().next()?;
        let unit = match sequence(rest, ch) {
            0 => Unit::Char(ch),
            n => Unit::Emoji(&rest[..n]),
        };
        self.at += unit.len();
        Some((at, unit))
    }
}

const JOINER: char = '\u{200d}';
const AS_TEXT: char = '\u{fe0e}';
const AS_PICTURE: char = '\u{fe0f}';
const KEYCAP: char = '\u{20e3}';

/// Chars that only shape an emoji or a line break, and draw nothing.
pub(crate) fn unseen(ch: char) -> bool {
    matches!(
        ch,
        '\u{200b}' | '\u{200c}' | JOINER | '\u{2060}' | AS_TEXT | AS_PICTURE
    ) || tag(ch)
}

/// Spells a region after a black flag: England, Scotland, Wales.
fn tag(ch: char) -> bool {
    matches!(ch, '\u{e0020}'..='\u{e007f}')
}

fn tone(ch: char) -> bool {
    matches!(ch, '\u{1f3fb}'..='\u{1f3ff}')
}

/// Half a flag: two of these name a country.
fn regional(ch: char) -> bool {
    matches!(ch, '\u{1f1e6}'..='\u{1f1ff}')
}

/// Whether an emoji may start with `ch`: a quick no for most text.
pub fn may_start(ch: char) -> bool {
    match ch {
        '0'..='9' | '#' | '*' => true,
        // The alphabets, kana and CJK hold none.
        '\0'..='\u{a8}'
        | '\u{af}'..='\u{203b}'
        | '\u{2e80}'..='\u{302f}'
        | '\u{303e}'..='\u{3296}'
        | '\u{329a}'..='\u{1efff}' => false,
        _ => true,
    }
}

/// The bytes of the emoji `s` starts with, when it draws as one picture. 0
/// when it starts with text, or the device has no such picture. For an
/// editor, whose cursor steps over it as one.
pub fn picture_len(s: &str) -> usize {
    let n = s.chars().next().map_or(0, |ch| sequence(s, ch));
    if n > 0 && whole(&s[..n]).is_some() {
        n
    } else {
        0
    }
}

/// The bytes of the emoji `s` starts with, whose first char is `ch`. 0 when
/// it starts with text.
fn sequence(s: &str, ch: char) -> usize {
    if !may_start(ch) {
        return 0;
    }
    if ch.is_ascii() {
        return keycap_len(s);
    }
    if regional(ch) {
        let pair = s[ch.len_utf8()..].chars().next().filter(|c| regional(*c));
        return ch.len_utf8() + pair.map_or(0, char::len_utf8);
    }
    let Some((mut n, mut picture)) = element(s) else {
        return 0;
    };
    while let Some((more, _)) = s[n..].strip_prefix(JOINER).and_then(element) {
        n += JOINER.len_utf8() + more;
        picture = true;
    }
    if picture { n } else { 0 }
}

fn keycap_len(s: &str) -> usize {
    let rest = &s[1..];
    let rest = rest.strip_prefix(AS_PICTURE).unwrap_or(rest);
    match rest.strip_prefix(KEYCAP) {
        Some(rest) => s.len() - rest.len(),
        None => 0,
    }
}

/// One emoji of a joined run: its bytes, and whether it is a picture on its
/// own. `None` when `s` starts with text, or with an emoji asked for as text.
fn element(s: &str) -> Option<(usize, bool)> {
    let mut chars = s.chars().peekable();
    let base = chars.next()?;
    let text = in_ranges(TEXT_FIRST, base);
    if !(text || picture_first(base)) || chars.peek() == Some(&AS_TEXT) {
        return None;
    }
    let mut n = base.len_utf8();
    let mut picture = !text;
    if let Some(c) = chars.next_if_eq(&AS_PICTURE) {
        n += c.len_utf8();
        picture = true;
    }
    if let Some(c) = chars.next_if(|&c| tone(c) && !tone(base)) {
        n += c.len_utf8();
        picture = true;
    }
    while let Some(c) = chars.next_if(|&c| tag(c)) {
        n += c.len_utf8();
    }
    Some((n, picture))
}

fn picture_first(ch: char) -> bool {
    matches!(ch, '\u{1f000}'..='\u{1faff}') && !regional(ch) || in_ranges(PICTURE_FIRST, ch)
}

fn in_ranges(ranges: &[(u32, u32)], ch: char) -> bool {
    let cp = ch as u32;
    let i = ranges.partition_point(|r| r.1 < cp);
    ranges.get(i).is_some_and(|r| r.0 <= cp)
}

/// Emoji that Unicode draws as text unless U+FE0F follows (emoji-data.txt
/// 17.0: Emoji without Emoji_Presentation).
#[rustfmt::skip]
const TEXT_FIRST: &[(u32, u32)] = &[
    (0xa9, 0xa9), (0xae, 0xae), (0x203c, 0x203c), (0x2049, 0x2049), (0x2122, 0x2122),
    (0x2139, 0x2139), (0x2194, 0x2199), (0x21a9, 0x21aa), (0x2328, 0x2328), (0x23cf, 0x23cf),
    (0x23ed, 0x23ef), (0x23f1, 0x23f2), (0x23f8, 0x23fa), (0x24c2, 0x24c2), (0x25aa, 0x25ab),
    (0x25b6, 0x25b6), (0x25c0, 0x25c0), (0x25fb, 0x25fc), (0x2600, 0x2604), (0x260e, 0x260e),
    (0x2611, 0x2611), (0x2618, 0x2618), (0x261d, 0x261d), (0x2620, 0x2620), (0x2622, 0x2623),
    (0x2626, 0x2626), (0x262a, 0x262a), (0x262e, 0x262f), (0x2638, 0x263a), (0x2640, 0x2640),
    (0x2642, 0x2642), (0x265f, 0x2660), (0x2663, 0x2663), (0x2665, 0x2666), (0x2668, 0x2668),
    (0x267b, 0x267b), (0x267e, 0x267e), (0x2692, 0x2692), (0x2694, 0x2697), (0x2699, 0x2699),
    (0x269b, 0x269c), (0x26a0, 0x26a0), (0x26a7, 0x26a7), (0x26b0, 0x26b1), (0x26c8, 0x26c8),
    (0x26cf, 0x26cf), (0x26d1, 0x26d1), (0x26d3, 0x26d3), (0x26e9, 0x26e9), (0x26f0, 0x26f1),
    (0x26f4, 0x26f4), (0x26f7, 0x26f9), (0x2702, 0x2702), (0x2708, 0x2709), (0x270c, 0x270d),
    (0x270f, 0x270f), (0x2712, 0x2712), (0x2714, 0x2714), (0x2716, 0x2716), (0x271d, 0x271d),
    (0x2721, 0x2721), (0x2733, 0x2734), (0x2744, 0x2744), (0x2747, 0x2747), (0x2763, 0x2764),
    (0x27a1, 0x27a1), (0x2934, 0x2935), (0x2b05, 0x2b07), (0x3030, 0x3030), (0x303d, 0x303d),
    (0x3297, 0x3297), (0x3299, 0x3299), (0x1f170, 0x1f171), (0x1f17e, 0x1f17f), (0x1f202, 0x1f202),
    (0x1f237, 0x1f237), (0x1f321, 0x1f321), (0x1f324, 0x1f32c), (0x1f336, 0x1f336),
    (0x1f37d, 0x1f37d), (0x1f396, 0x1f397), (0x1f399, 0x1f39b), (0x1f39e, 0x1f39f),
    (0x1f3cb, 0x1f3ce), (0x1f3d4, 0x1f3df), (0x1f3f3, 0x1f3f3), (0x1f3f5, 0x1f3f5),
    (0x1f3f7, 0x1f3f7), (0x1f43f, 0x1f43f), (0x1f441, 0x1f441), (0x1f4fd, 0x1f4fd),
    (0x1f549, 0x1f54a), (0x1f56f, 0x1f570), (0x1f573, 0x1f579), (0x1f587, 0x1f587),
    (0x1f58a, 0x1f58d), (0x1f590, 0x1f590), (0x1f5a5, 0x1f5a5), (0x1f5a8, 0x1f5a8),
    (0x1f5b1, 0x1f5b2), (0x1f5bc, 0x1f5bc), (0x1f5c2, 0x1f5c4), (0x1f5d1, 0x1f5d3),
    (0x1f5dc, 0x1f5de), (0x1f5e1, 0x1f5e1), (0x1f5e3, 0x1f5e3), (0x1f5e8, 0x1f5e8),
    (0x1f5ef, 0x1f5ef), (0x1f5f3, 0x1f5f3), (0x1f5fa, 0x1f5fa), (0x1f6cb, 0x1f6cb),
    (0x1f6cd, 0x1f6cf), (0x1f6e0, 0x1f6e5), (0x1f6e9, 0x1f6e9), (0x1f6f0, 0x1f6f0),
    (0x1f6f3, 0x1f6f3),
];

/// The ones Unicode draws as pictures below U+10000. Above it they are all
/// in U+1F000 to U+1FAFF, where new ones land too.
#[rustfmt::skip]
const PICTURE_FIRST: &[(u32, u32)] = &[
    (0x231a, 0x231b), (0x23e9, 0x23ec), (0x23f0, 0x23f0), (0x23f3, 0x23f3), (0x25fd, 0x25fe),
    (0x2614, 0x2615), (0x2648, 0x2653), (0x267f, 0x267f), (0x2693, 0x2693), (0x26a1, 0x26a1),
    (0x26aa, 0x26ab), (0x26bd, 0x26be), (0x26c4, 0x26c5), (0x26ce, 0x26ce), (0x26d4, 0x26d4),
    (0x26ea, 0x26ea), (0x26f2, 0x26f3), (0x26f5, 0x26f5), (0x26fa, 0x26fa), (0x26fd, 0x26fd),
    (0x2705, 0x2705), (0x270a, 0x270b), (0x2728, 0x2728), (0x274c, 0x274c), (0x274e, 0x274e),
    (0x2753, 0x2755), (0x2757, 0x2757), (0x2795, 0x2797), (0x27b0, 0x27b0), (0x27bf, 0x27bf),
    (0x2b1b, 0x2b1c), (0x2b50, 0x2b50), (0x2b55, 0x2b55),
];

/// A piece of what an emoji draws as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Picture(Picture),
    /// No picture: the char, as text draws it.
    Char(char),
}

/// Runs `f` over what `seq` draws as. That is one picture, in yellow when
/// there is none in its skin tone. A sequence newer than the pictures draws
/// as the emoji it joins.
pub(crate) fn parts(seq: &str, mut f: impl FnMut(Part)) {
    if let Some(p) = whole(seq) {
        return f(Part::Picture(p));
    }
    for one in seq.split(JOINER) {
        if let Some(p) = whole(one) {
            f(Part::Picture(p));
            continue;
        }
        // A pair that names no country shows its letters. Of anything else
        // the base is left.
        let base = one.chars().next();
        let n = if base.is_some_and(regional) { 2 } else { 1 };
        for ch in one.chars().take(n) {
            f(picture_of(ch).map_or(Part::Char(ch), Part::Picture));
        }
    }
}

fn whole(seq: &str) -> Option<Picture> {
    pack::find(seq.chars()).or_else(|| {
        let toned = seq.chars().skip(1).any(tone);
        let base = seq.chars().next();
        toned
            .then(|| {
                pack::find(
                    base.into_iter()
                        .chain(seq.chars().skip(1).filter(|c| !tone(*c))),
                )
            })
            .flatten()
    })
}

/// The picture of one char, for text no font has.
pub(crate) fn picture_of(ch: char) -> Option<Picture> {
    pack::find(std::iter::once(ch))
}

/// A picture in the pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Picture {
    index: u32,
    /// A sign in one dark ink, such as a tick: it takes the text's colour,
    /// or it would be lost on a dark palette.
    pub sign: bool,
}

impl Picture {
    /// Scaled to `size` px, from a small cache.
    pub fn at(self, size: i32) -> Option<Rc<Image>> {
        pack::image(self.index, size as u32)
    }
}

/// What Twemoji draws in its one dark ink and means as a sign, not as
/// something black.
#[cfg(feature = "cjk")]
const SIGNS: &str = "©®™♠♣✔✖✴➕➖➗➰〰💲🔙🔚🔛🔜🔝🟰";

#[cfg(feature = "cjk")]
mod pack {
    use super::{AS_PICTURE, Image, Picture, Rc, SIGNS};
    use crate::font::fallback::map;
    use std::cell::RefCell;
    use std::collections::HashMap;

    const PATH: &str = "/usr/share/gh0st/emoji/twemoji.pack";
    const MAGIC: &[u8; 8] = b"GH0STEMJ";
    const HEAD: usize = 12;
    const ROW: usize = 16;
    const CACHE_MAX: usize = 256;

    #[derive(Default)]
    struct State {
        /// `None` until the first emoji.
        pack: Option<Option<Pack>>,
        cache: HashMap<(u32, u32), Option<Rc<Image>>>,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    #[derive(Clone, Copy)]
    struct Pack {
        data: &'static [u8],
        count: usize,
    }

    impl Pack {
        fn open(path: &str) -> Option<Pack> {
            let data = map(path)?;
            let head = data.get(..HEAD)?;
            let count = u32::from_le_bytes(head[8..].try_into().ok()?) as usize;
            let rows = count.checked_mul(ROW)?.checked_add(HEAD)?;
            (head.starts_with(MAGIC) && rows <= data.len()).then_some(Pack { data, count })
        }

        /// The bytes row `i` names: its key at field 0, its PNG at field 2.
        fn bytes(&self, i: usize, field: usize) -> Option<&'static [u8]> {
            let at = |n: usize| {
                let at = HEAD + i * ROW + n * 4;
                let b = self.data.get(at..at + 4)?;
                Some(u32::from_le_bytes(b.try_into().ok()?) as usize)
            };
            let start = at(field)?;
            self.data.get(start..start.checked_add(at(field + 1)?)?)
        }

        fn key(&self, i: usize) -> Option<&'static str> {
            std::str::from_utf8(self.bytes(i, 0)?).ok()
        }
    }

    fn pack() -> Option<Pack> {
        STATE.with(|s| *s.borrow_mut().pack.get_or_insert_with(open))
    }

    fn open() -> Option<Pack> {
        if let Some(p) = std::env::var("GH0ST_EMOJI_PACK")
            .ok()
            .and_then(|p| Pack::open(&p))
        {
            return Some(p);
        }
        // Tests and mockups on a host draw the checkout's.
        #[cfg(any(test, debug_assertions))]
        {
            let repo = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/emoji/twemoji.pack"
            );
            if let Some(p) = Pack::open(repo) {
                return Some(p);
            }
        }
        Pack::open(PATH)
    }

    /// The picture of `seq`, with or without its U+FE0F: keys have none.
    pub fn find(seq: impl Iterator<Item = char> + Clone) -> Option<Picture> {
        let p = pack()?;
        let seq = seq.filter(|c| *c != AS_PICTURE);
        let (mut lo, mut hi) = (0, p.count);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match p.key(mid)?.chars().cmp(seq.clone()) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => {
                    let mut one = seq.clone();
                    let sign =
                        one.next().is_some_and(|c| SIGNS.contains(c)) && one.next().is_none();
                    return Some(Picture {
                        index: mid as u32,
                        sign,
                    });
                }
            }
        }
        None
    }

    #[cfg(test)]
    pub fn keys() -> Vec<&'static str> {
        let p = pack().unwrap();
        (0..p.count).map(|i| p.key(i).unwrap()).collect()
    }

    pub fn image(index: u32, size: u32) -> Option<Rc<Image>> {
        let png = pack()?.bytes(index as usize, 2)?;
        STATE.with(|s| {
            let cache = &mut s.borrow_mut().cache;
            if let Some(img) = cache.get(&(index, size)) {
                return img.clone();
            }
            if cache.len() >= CACHE_MAX {
                cache.clear();
            }
            let img = Image::from_png(png, size).ok().map(Rc::new);
            cache.insert((index, size), img.clone());
            img
        })
    }
}

/// Without the outline font there are no pictures either.
#[cfg(not(feature = "cjk"))]
mod pack {
    use super::{Image, Picture, Rc};

    pub fn find(_: impl Iterator<Item = char> + Clone) -> Option<Picture> {
        None
    }

    pub fn image(_: u32, _: u32) -> Option<Rc<Image>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emoji(s: &str) -> Vec<&str> {
        units(s)
            .filter_map(|(_, u)| match u {
                Unit::Emoji(seq) => Some(seq),
                Unit::Char(_) => None,
            })
            .collect()
    }

    fn drawn(seq: &str) -> Vec<Part> {
        let mut all = Vec::new();
        parts(seq, |p| all.push(p));
        all
    }

    #[test]
    fn every_emoji_may_start_with_its_first_char() {
        for (a, b) in TEXT_FIRST.iter().chain(PICTURE_FIRST) {
            assert!((*a..=*b).filter_map(char::from_u32).all(may_start), "{a:x}");
        }
        assert!(('\u{1f000}'..='\u{1faff}').all(may_start));
        assert!(pack::keys().iter().all(|k| k.starts_with(may_start)));
    }

    #[test]
    fn a_sequence_is_one_emoji() {
        for s in [
            "\u{1f600}",
            "\u{1f44d}\u{1f3fd}",
            "\u{1f1fa}\u{1f1e6}",
            "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
            "\u{2764}\u{fe0f}",
            "\u{2764}\u{fe0f}\u{200d}\u{1f525}",
            "1\u{fe0f}\u{20e3}",
            "\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}",
        ] {
            assert_eq!(emoji(s), [s]);
            assert_eq!(emoji(&format!("a{s}b{s}")), [s, s]);
            assert!(matches!(drawn(s)[..], [Part::Picture(_)]), "{s}");
        }
        assert_eq!(
            emoji("\u{1f1fa}\u{1f1e6}\u{1f1e9}\u{1f1ea}").len(),
            2,
            "two flags"
        );
        assert_eq!(emoji("\u{1f3fb}\u{1f3fc}").len(), 2, "two swatches");
    }

    #[test]
    fn symbols_are_text_until_asked_for_as_pictures() {
        for s in [
            "\u{2122}",
            "\u{25b6}",
            "\u{2665}",
            "\u{26a0}",
            "\u{2600}\u{fe0e}",
        ] {
            assert!(emoji(s).is_empty(), "{s}");
        }
        assert!(emoji("\u{1f600}\u{fe0e}").is_empty());
        for s in ["12 #3*", "\u{416}\u{457}", "\u{4f60}\u{597d}", "a\u{200d}b"] {
            assert!(emoji(s).is_empty(), "{s}");
        }
    }

    #[test]
    fn units_cover_the_text_in_order() {
        let s = "a\u{1f600}\u{fe0e}1\u{fe0f}2\u{200d}\u{1f1fa}x\u{1f468}\u{200d}!";
        let mut end = 0;
        for (at, u) in units(s) {
            assert_eq!(at, end);
            end += u.len();
        }
        assert_eq!(end, s.len());
    }

    #[test]
    fn without_a_picture_of_its_own_a_sequence_draws_its_parts() {
        let one = |s: &str| drawn(s)[..].to_vec();
        assert_eq!(one("\u{1f600}\u{1f3fd}"), one("\u{1f600}"), "no such tone");
        let cat_dog = one("\u{1f431}\u{200d}\u{1f436}");
        assert_eq!(cat_dog, [one("\u{1f431}"), one("\u{1f436}")].concat());
        let no_country = one("\u{1f1fd}\u{1f1fd}");
        assert_eq!(no_country, one("\u{1f1fd}").repeat(2));
        assert_eq!(
            one("\u{1f0a1}"),
            [Part::Char('\u{1f0a1}')],
            "a playing card"
        );
    }

    #[cfg(feature = "cjk")]
    #[test]
    fn every_picture_is_reached_by_its_own_sequence() {
        let all = pack::keys();
        assert!(all.len() > 4000, "{}", all.len());
        for (i, key) in all.iter().enumerate() {
            // A symbol, which is text without it.
            let s = if units(key).any(|(_, u)| matches!(u, Unit::Char(_))) {
                format!("{key}\u{fe0f}")
            } else {
                key.to_string()
            };
            assert_eq!(emoji(&s), [s.as_str()], "{s}");
            assert!(
                matches!(drawn(&s)[..], [Part::Picture(p)] if p.index == i as u32),
                "{s}"
            );
        }
    }
}
