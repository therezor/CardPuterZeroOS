//! Word wrap, one copy for every program.

use crate::emoji::{Unit, units};
use crate::font::Font;

/// Greedy word wrap of `s` in `f` to `w` pixels. Each `\n` starts a
/// paragraph, and an empty one stays as an empty line. A word wider than
/// the line is left to elide.
pub fn wrap(f: Font, s: &str, w: i32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in s.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if f.measure(&candidate) <= w || line.is_empty() {
                line = candidate;
            } else {
                lines.push(std::mem::replace(&mut line, word.to_string()));
            }
        }
        lines.push(line);
    }
    lines
}

/// One paragraph wrapped to at most `max` lines: the rest joins the last,
/// which the caller then elides.
pub fn wrap_max(f: Font, s: &str, w: i32, max: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in s.split(' ') {
        let next = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if f.measure(&next) > w && !line.is_empty() && lines.len() + 1 < max {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = next;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// One paragraph wrapped to `w` pixels with nothing left to elide: it
/// breaks at spaces, between CJK characters, which have none, and inside a
/// word wider than the line, such as a path.
pub fn fold(f: Font, s: &str, w: i32) -> Vec<String> {
    let s = s.trim();
    let mut lines = Vec::new();
    // Where this line starts, and the last place it may break.
    let (mut start, mut brk) = (0, 0);
    let (mut prev, mut wide) = (' ', 0);
    for (i, u) in units(s) {
        let ch = match u {
            Unit::Char(ch) => ch,
            Unit::Emoji(_) => EMOJI,
        };
        if may_break(prev, ch) {
            brk = i;
        }
        prev = ch;
        let adv = f.advance(u);
        wide += adv;
        if ch.is_whitespace() {
            continue;
        }
        while (wide + 32) >> 6 > w.max(0) as u32 {
            let at = if brk > start { brk } else { i };
            if at == start {
                break;
            }
            lines.push(s[start..at].trim_end().to_string());
            start = at;
            wide = units(&s[start..i]).map(|(_, u)| f.advance(u)).sum::<u32>() + adv;
        }
    }
    if start < s.len() {
        lines.push(s[start..].to_string());
    }
    lines
}

/// Stands for any emoji in [`may_break`]: a line breaks between two, as it
/// does between CJK characters.
const EMOJI: char = '\u{1f600}';

/// Whether a line may end after `a` and the next start with `b`.
fn may_break(a: char, b: char) -> bool {
    if a.is_whitespace() || b.is_whitespace() {
        return a.is_whitespace() && !b.is_whitespace();
    }
    // Korean isn't here: it puts spaces between words.
    let cjk = |c: char| matches!(c as u32, 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x1F600 | 0x20000..=0x3FFFF);
    const CLOSES: &str = "，。、！？：；）」』】》〉”’…·ー,.!?:;)]}%";
    const OPENS: &str = "（「『【《〈“‘([{";
    (cjk(a) || cjk(b)) && !CLOSES.contains(b) && !OPENS.contains(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Theme;

    #[test]
    fn wraps_on_spaces_and_keeps_paragraphs() {
        let t = Theme::default();
        let lines = wrap(t.f.body, "one two three four five six seven", 80);
        assert!(lines.len() > 1);
        assert!(
            lines
                .iter()
                .all(|l| t.f.body.measure(l) <= 80 || !l.contains(' '))
        );
        assert_eq!(wrap(t.f.body, "a\nb", 300), ["a", "b"]);
    }

    #[test]
    fn past_the_most_lines_the_rest_joins_the_last() {
        let t = Theme::default();
        let long = "word ".repeat(40);
        let lines = wrap_max(t.f.small, long.trim(), 100, 3);
        assert_eq!(lines.len(), 3);
        assert!(t.f.small.measure(&lines[2]) > 100);
    }

    #[test]
    fn a_fold_leaves_nothing_wider_than_the_line() {
        let t = Theme::default();
        let path = "Saved to /home/pi/Documents/recordings/2026-12-22/interview-final.wav";
        let zh = "此应用需要系统没有的软件包，请先在终端里安装 gh0st kali，然后再试一次。";
        for f in [t.f.small, t.f.small_bold, t.f.body_bold] {
            for s in ["one two  three four five", path, zh, "W", ""] {
                for w in [30, 90, 230] {
                    let lines = fold(f, s, w);
                    assert!(lines.iter().all(|l| f.measure(l) <= w), "{lines:?} in {w}");
                    let bare = |s: &str| s.replace(' ', "");
                    assert_eq!(bare(&lines.concat()), bare(s));
                }
            }
        }
        assert!(fold(t.f.small, "", 90).is_empty());
        assert_eq!(fold(t.f.small, "ab", 0), ["a", "b"], "it always moves on");
    }

    #[test]
    fn a_fold_breaks_where_a_reader_would() {
        let t = Theme::default();
        let w = t.f.small.measure("one two");
        assert_eq!(fold(t.f.small, "one two three", w), ["one two", "three"]);
        // No line starts with a closing mark.
        let zh = "软件包，软件包，软件包，软件包。";
        for w in 40..120 {
            let lines = fold(t.f.small, zh, w);
            assert!(
                !lines.iter().any(|l| l.starts_with(['，', '。'])),
                "{lines:?}"
            );
        }
    }
}
