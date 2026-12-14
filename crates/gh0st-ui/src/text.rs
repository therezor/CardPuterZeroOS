//! Word wrap, one copy for every program.

use crate::font::{Font, has_cjk};

/// Greedy word wrap of `s` in `f` to `w` pixels. Each `\n` starts a
/// paragraph, and an empty one stays as an empty line. A word wider than
/// the line is left to elide.
pub fn wrap(f: Font, s: &str, w: i32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in s.split('\n') {
        if has_cjk(para) {
            lines.extend(f.wrap(para, w));
            continue;
        }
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
    if max > 0 && has_cjk(s) {
        let mut lines = f.wrap(s, w);
        if lines.len() > max {
            let rest = lines.split_off(max);
            lines[max - 1].push_str(&rest.concat());
        }
        return lines;
    }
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
    fn chinese_help_wraps_without_spaces_or_losing_text() {
        let t = Theme::default();
        let help = "可用名称、地区代码、全拼或拼音首字母搜索。";
        let lines = wrap(t.f.body, help, 72);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|line| t.f.body.measure(line) <= 72));
        assert_eq!(lines.concat(), help);
        let limited = wrap_max(t.f.body, help, 72, 2);
        assert_eq!(limited.len(), 2);
        assert_eq!(limited.concat(), help);
    }
}
