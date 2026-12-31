//! The editor page driven by keys, in virtual time.

use gh0st_app::portal::PickMode;
use gh0st_app::testing::Driver;
use gh0st_text::app::{Editor, KeyModel, Options};
use std::path::{Path, PathBuf};

fn temp(name: &str, text: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gh0st-text-page-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    p
}

fn open(p: &Path, keys: KeyModel) -> Driver {
    let opts = Options {
        keys: Some(keys),
        data: Some(data()),
        ..Options::default()
    };
    let mut d = Driver::new(Editor::open(Some(p), opts));
    d.wait(100);
    d
}

#[test]
fn typing_and_saving_write_the_file() {
    let p = temp("save.txt", b"one\ntwo\n");
    let mut d = open(&p, KeyModel::Modeless);
    d.keys("fn+x\nfn+n\ntype  more\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"one\ntwo more\n");
    assert_eq!(d.toast(), Some("Saved"));
    assert!(d.lint().is_empty());
}

#[test]
fn home_goes_to_the_line_start() {
    let p = temp("home.txt", b"one\ntwo\n");
    let mut d = open(&p, KeyModel::Modeless);
    // A script names the driver's Fn+K `home`. The device sends it with
    // Fn still down, as the second line does.
    d.keys("fn+n\nhome\ntype >\nfn+x\nfn+n\ndown fn\nhome\nup fn\ntype <\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b">one\n<two\n");
}

#[test]
fn undo_and_redo_reach_the_saved_text() {
    let p = temp("undo.txt", b"abc\n");
    let mut d = open(&p, KeyModel::Modeless);
    d.keys("type xyz\nctrl+z\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"abc\n");
    d.keys("ctrl+y\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"xyzabc\n");
}

#[test]
fn closing_with_changes_asks_to_save() {
    let p = temp("quit.txt", b"keep\n");
    let mut d = open(&p, KeyModel::Modeless);
    // Esc has nothing to do on a saved file, and asks about an edited
    // one: the bar's back arrow says which.
    d.listen().shell_hello(&["5", "bar"]);
    let arrow = |d: &mut Driver| {
        d.frame();
        let bars: Vec<String> = d
            .heard()
            .into_iter()
            .filter(|m| m.starts_with("bar"))
            .collect();
        bars.last().map(|b| b.ends_with(" 1"))
    };
    assert_eq!(arrow(&mut d), Some(false));
    d.keys("type x");
    assert_eq!(arrow(&mut d), Some(true));
    d.keys("esc");
    assert_eq!(d.dialog().map(|(t, _)| t), Some("Save quit.txt?"));
    d.keys("enter");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"xkeep\n");
    assert!(d.quit());
}

#[test]
fn view_mode_moves_and_enter_edits() {
    let p = temp("modal.txt", b"first\nsecond\n");
    let mut d = open(&p, KeyModel::Modal);
    // Letters move in View, and type nothing.
    d.keys("x\nc\nenter\ntype Z\nesc\nctrl+s");
    d.wait(100);
    // Ctrl+S works from View too.
    d.keys("ctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"first\nsZecond\n");
}

#[test]
fn find_goes_round_to_the_top() {
    let p = temp("find.txt", b"alpha\nbeta\nalpha again\n");
    let mut d = open(&p, KeyModel::Modeless);
    d.keys("ctrl+f\ntype again\nenter");
    d.wait(100);
    d.keys("esc\nctrl+f\ntype alpha\nenter");
    d.wait(100);
    // No alpha after "again": round to the top.
    d.keys("esc\ntype X\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"Xalpha\nbeta\nalpha again\n");
}

#[test]
fn a_binary_file_opens_read_only_as_hex() {
    let p = temp("bin.dat", b"\x00\x01\x02text");
    let mut d = open(&p, KeyModel::Modeless);
    d.keys("type abc\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"\x00\x01\x02text");
    assert!(d.lint().is_empty());
}

#[test]
fn an_idle_editor_wakes_for_nothing() {
    let mut big = Vec::new();
    while big.len() < 3 << 20 {
        big.extend_from_slice(b"a line of a log that goes on\n");
    }
    let p = temp("idle.log", &big);
    let mut d = open(&p, KeyModel::Modeless);
    // Let the index finish.
    d.wait(5_000);
    let wakes = d.idle_wakes(600_000);
    assert!(wakes <= 11, "{wakes}: the clock's minute and nothing more");
}

#[test]
fn a_file_opens_to_read_and_a_key_changes_nothing() {
    let p = temp("read.txt", b"one\ntwo\n");
    let opts = Options {
        data: Some(data()),
        ..Options::default()
    };
    let mut d = Driver::new(Editor::open(Some(&p), opts));
    d.wait(100);
    d.keys("type xyz");
    d.keys("esc");
    assert!(d.dialog().is_none(), "nothing to save");
    assert_eq!(std::fs::read(&p).unwrap(), b"one\ntwo\n");
}

#[test]
fn quitting_with_changes_saves_keeps_editing_or_discards_held() {
    let p = temp("three.txt", b"one\n");
    let mut d = open(&p, KeyModel::Modal);
    let keys = |d: &mut Driver, script: &str| {
        for k in script.lines() {
            d.keys(k);
            d.wait(50);
        }
    };
    // Edit, type, back to reading, then Esc asks.
    keys(&mut d, "enter\ntype x\nesc\nesc");
    assert_eq!(d.dialog().map(|x| x.0), Some("Save three.txt?"));
    // Esc keeps editing.
    keys(&mut d, "esc");
    assert!(d.dialog().is_none() && !d.quit());
    // A tap on 7 discards nothing; held, the changes go and the page closes.
    keys(&mut d, "esc\n7");
    assert!(!d.quit());
    assert!(d.dialog().is_some(), "still asking");
    d.keys("down 7").wait(900).keys("up 7");
    assert!(d.quit());
    assert_eq!(std::fs::read(&p).unwrap(), b"one\n");
}

fn data() -> PathBuf {
    let d = std::env::temp_dir().join(format!("gh0st-text-data-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn editing(p: &Path) -> Driver {
    let opts = Options {
        keys: Some(KeyModel::Modeless),
        data: Some(data()),
        ..Options::default()
    };
    let mut d = Driver::new(Editor::open(Some(p), opts));
    d.wait(100);
    d
}

#[test]
fn enter_after_an_open_bracket_indents_and_puts_the_closer_below() {
    let p = temp("indent.rs", b"fn a() {}\n");
    let mut d = editing(&p);
    d.keys("ctrl+e\nfn+z\nenter\ntype x;\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"fn a() {\n    x;\n}\n");
}

#[test]
fn backspace_takes_a_whole_emoji_but_a_char_of_one_in_a_long_line() {
    let p = temp("emoji.txt", "a👍🏽👨‍👩‍👧\n".as_bytes());
    let mut d = editing(&p);
    d.keys("ctrl+e\nbackspace\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), "a👍🏽\n".as_bytes());
    d.keys("backspace\nbackspace\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"\n");
    // Read from its middle, where a flag's halves can't be told apart.
    let long = "x".repeat(20 << 10);
    let p = temp("emoji-long.txt", format!("{long}🇺🇦\n").as_bytes());
    let mut d = editing(&p);
    d.keys("ctrl+e\nbackspace\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), format!("{long}🇺\n").as_bytes());
}

#[test]
fn a_closer_on_a_blank_line_steps_back_one_indent() {
    let p = temp("dedent.rs", b"fn a() {\n    x;\n");
    let mut d = editing(&p);
    d.keys("fn+x\nctrl+e\nenter\ntype }\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"fn a() {\n    x;\n}\n");
}

#[test]
fn comment_toggles_the_lines_in_one_undo() {
    let p = temp("toggle.py", b"a = 1\n  b = 2\n\nc = 3\n");
    let mut d = editing(&p);
    // Select from the first line into the last, then toggle.
    d.keys("shift+fn+x\nshift+fn+x\nshift+fn+x\nshift+fn+c\nctrl+k\nctrl+s");
    d.wait(100);
    assert_eq!(
        std::fs::read(&p).unwrap(),
        b"# a = 1\n#   b = 2\n\n# c = 3\n"
    );
    d.keys("ctrl+k\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"a = 1\n  b = 2\n\nc = 3\n");
    d.keys("ctrl+z\nctrl+s");
    d.wait(100);
    assert_eq!(
        std::fs::read(&p).unwrap(),
        b"# a = 1\n#   b = 2\n\n# c = 3\n"
    );
}

fn wrapping(p: &Path, wrap: bool) -> Driver {
    let opts = Options {
        keys: Some(KeyModel::Modeless),
        data: Some(data()),
        wrap: Some(wrap),
        ..Options::default()
    };
    // The panel: where a line wraps follows the screen's width.
    let mut d = Driver::sized(Editor::open(Some(p), opts), 320, 170);
    d.wait(100);
    d
}

#[test]
fn down_moves_by_rows_on_screen_when_long_lines_wrap() {
    let mut text = vec![b'a'; 120];
    text.extend_from_slice(b"\nb\n");
    let p = temp("wrap.txt", &text);
    let mut d = wrapping(&p, true);
    d.keys("fn+x\ntype X\nctrl+s");
    d.wait(100);
    let got = std::fs::read(&p).unwrap();
    let x = got.iter().position(|&b| b == b'X').unwrap();
    assert!(
        (40..70).contains(&x),
        "X went into the long line's second row, at {x}"
    );
    assert!(got.ends_with(b"\nb\n"));
    assert!(d.lint().is_empty());

    let p = temp("nowrap.txt", &text);
    let mut d = wrapping(&p, false);
    d.keys("fn+x\ntype X\nctrl+s");
    d.wait(100);
    assert!(std::fs::read(&p).unwrap().ends_with(b"\nXb\n"));
}

#[test]
fn the_end_of_a_wrapped_file_comes_into_view() {
    let mut text = Vec::new();
    for _ in 0..40 {
        text.extend_from_slice(&[b'w'; 150]);
        text.push(b'\n');
    }
    text.extend_from_slice(b"last\n");
    let p = temp("wraptail.txt", &text);
    let mut d = wrapping(&p, true);
    // To the end of the file: the last line must be drawn.
    d.keys("ctrl+down");
    d.wait(50);
    assert!(d.lint().is_empty());
    d.keys("type Z\nctrl+s");
    d.wait(100);
    assert!(std::fs::read(&p).unwrap().ends_with(b"last\nZ"));
}

/// The cursor's bar shows: a column of accent below the top bar.
fn shows_cursor(d: &mut Driver) -> bool {
    let accent = gh0st_app::gfx::Theme::default().c.accent;
    let f = d.frame();
    (0..f.width()).any(|x| (20..f.height()).filter(|&y| f.get(x, y) == accent).count() >= 10)
}

#[test]
fn typing_at_a_long_wrapped_line_s_end_keeps_the_cursor_on_screen() {
    let mut text = b"top\n".to_vec();
    text.extend(std::iter::repeat_n(b'w', 3000));
    text.extend_from_slice(b"\nend\n");
    let p = temp("wrapend.txt", &text);
    let mut d = wrapping(&p, true);
    assert!(shows_cursor(&mut d));
    d.keys("fn+x\nctrl+e");
    assert!(
        shows_cursor(&mut d),
        "at the line's end, rows below the top"
    );
    for _ in 0..4 {
        d.keys(&format!("type {}", "v".repeat(40)));
        assert!(shows_cursor(&mut d), "after a new row");
    }
    d.keys("fn+x");
    assert!(shows_cursor(&mut d), "on the next line");
}

#[test]
fn four_files_open_switch_and_close_one_at_a_time() {
    let a = temp("one.txt", b"one\n");
    let b = temp("two.txt", b"two\n");
    let mut d = editing(&a);
    d.open(&[b.as_path()]);
    assert_ne!(d.toast(), Some("Reloaded: changed on disk"), "as opened");
    d.keys("type B\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&b).unwrap(), b"Btwo\n");
    // Back to the first, type there; Alt+2 shows the second again.
    d.keys("ctrl+tab\ntype A\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&a).unwrap(), b"Aone\n");
    d.keys("alt+2\ntype C");
    // Closing a file with changes asks; held 7 drops them and shows the other.
    d.keys("ctrl+w");
    assert_eq!(d.dialog().map(|x| x.0), Some("Save two.txt?"));
    d.keys("down 7").wait(900).keys("up 7");
    assert!(!d.quit(), "one file is still open");
    assert_eq!(std::fs::read(&b).unwrap(), b"Btwo\n");
    d.keys("type Z\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&a).unwrap(), b"AZone\n");
    // Opening one that is open shows it, no second copy.
    d.open(&[a.as_path()]);
    d.keys("ctrl+w");
    assert!(d.quit(), "the last file closed the app");
}

fn fresh(dir: &Path) -> Driver {
    let opts = Options {
        keys: Some(KeyModel::Modeless),
        data: Some(dir.to_path_buf()),
        ..Options::default()
    };
    let mut d = Driver::in_home(Editor::open(None, opts), &dir.join("home"));
    d.wait(100);
    d
}

#[test]
fn with_no_file_open_asks_the_chooser_and_opens_what_it_picks() {
    let dir = std::env::temp_dir().join(format!("gh0st-text-start-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = temp("picked.txt", b"picked\n");
    let mut d = fresh(&dir);
    d.keys("enter");
    assert_eq!(d.picks().len(), 1, "Open asks the chooser");
    d.answer_pick(Some(vec![f.clone()]));
    d.keys("type X\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&f).unwrap(), b"Xpicked\n");
    // Next time, it is the first recent file, under Open and New.
    let mut d = fresh(&dir);
    d.keys("x\nx\nenter\ntype Y\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&f).unwrap(), b"YXpicked\n");
}

#[test]
fn the_start_page_moves_with_the_default_keys() {
    // Opens to read by default: the view's arrow commands must not take
    // the start page's keys.
    let dir = std::env::temp_dir().join(format!("gh0st-text-start-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let opts = Options {
        data: Some(dir.clone()),
        ..Options::default()
    };
    let mut d = Driver::in_home(Editor::open(None, opts), &dir.join("home"));
    d.wait(100);
    d.keys("x\nenter");
    assert!(d.picks().is_empty(), "New file, not the chooser");
    let mut d = Driver::in_home(
        Editor::open(
            None,
            Options {
                data: Some(dir.clone()),
                ..Options::default()
            },
        ),
        &dir.join("home"),
    );
    d.wait(100);
    d.keys("x\nf\nenter");
    assert_eq!(d.picks().len(), 1, "back up on Open a file");
}

#[test]
fn a_new_file_saves_where_the_chooser_says() {
    let dir = std::env::temp_dir().join(format!("gh0st-text-new-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("made.txt");
    let _ = std::fs::remove_file(&target);
    let mut d = fresh(&dir);
    d.keys("x\nenter\ntype hello\nctrl+s");
    assert_eq!(d.picks().len(), 1, "a new file asks where");
    d.answer_pick(Some(vec![target.clone()]));
    d.wait(200);
    assert_eq!(std::fs::read(&target).unwrap(), b"hello");
    // Saved, it is that file now: another save writes there with no ask.
    d.keys("type !\nctrl+s");
    d.wait(100);
    assert!(d.picks().is_empty());
    assert_eq!(std::fs::read(&target).unwrap(), b"hello!");
}

fn journaled(p: &Path, data: &Path) -> Driver {
    let opts = Options {
        keys: Some(KeyModel::Modeless),
        data: Some(data.to_path_buf()),
        ..Options::default()
    };
    let mut d = Driver::new(Editor::open(Some(p), opts));
    d.wait(100);
    d
}

fn journal_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("gh0st-text-jdata-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn edits_kept_when_paused_come_back_after_a_kill() {
    let data = journal_dir("kill");
    let p = temp("kept.txt", b"orig\n");
    let mut d = journaled(&p, &data);
    d.keys("type abc\nenter\nctrl+z\nctrl+y");
    // Fn+Tab: the app goes behind and the journal reaches the card.
    d.pause();
    drop(d);
    assert_eq!(std::fs::read(&p).unwrap(), b"orig\n", "nothing saved");
    let mut d = journaled(&p, &data);
    assert_eq!(d.dialog().map(|x| x.0), Some("Restore unsaved edits?"));
    d.keys("enter\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"abc\norig\n");
    // Saved: nothing to restore next time.
    drop(d);
    let d = journaled(&p, &data);
    assert!(d.dialog().is_none());
}

#[test]
fn a_torn_journal_restores_and_keeps_what_comes_after() {
    let data = journal_dir("torn");
    let p = temp("torn.txt", b"base\n");
    let mut d = journaled(&p, &data);
    d.keys("type one");
    d.pause();
    d.keys("type two");
    d.pause();
    drop(d);
    // Killed part way through the second write.
    let j = gh0st_text::journal::path_for(&data, &p);
    let len = std::fs::metadata(&j).unwrap().len();
    let f = std::fs::OpenOptions::new().write(true).open(&j).unwrap();
    f.set_len(len - 2).unwrap();
    drop(f);
    let mut d = journaled(&p, &data);
    d.keys("enter\nctrl+e\ntype three");
    d.pause();
    drop(d);
    let mut d = journaled(&p, &data);
    assert_eq!(d.dialog().map(|x| x.0), Some("Restore unsaved edits?"));
    d.keys("enter\nctrl+s");
    d.wait(100);
    // The torn "o" is gone; the rest, before and after, came back.
    assert_eq!(std::fs::read(&p).unwrap(), b"onetwbasethree\n");
}

#[test]
fn the_journal_follows_save_as() {
    let data = journal_dir("saveas");
    let p = temp("before.txt", b"x\n");
    let mut d = journaled(&p, &data);
    // Help, then the menu: Open, then Save as.
    d.keys("type a\nhelp\n8\nx\nenter");
    let target = data.join("after.txt");
    assert_eq!(d.picks().last().map(|s| s.mode), Some(PickMode::Save));
    assert_eq!(
        d.picks().last().map(|s| s.name.as_str()),
        Some("before.txt")
    );
    d.answer_pick(Some(vec![target.clone()]));
    d.wait(200);
    assert_eq!(std::fs::read(&target).unwrap(), b"ax\n");
    d.keys("ctrl+up\ntype b");
    d.pause();
    drop(d);
    assert!(
        journaled(&p, &data).dialog().is_none(),
        "not the old name's"
    );
    let mut d = journaled(&target, &data);
    assert_eq!(d.dialog().map(|x| x.0), Some("Restore unsaved edits?"));
    d.keys("enter\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&target).unwrap(), b"bax\n");
}

#[test]
fn edits_reach_the_card_two_seconds_after_typing() {
    let data = journal_dir("timer");
    let p = temp("timed.txt", b"t\n");
    let mut d = journaled(&p, &data);
    d.keys("type xy");
    let j = gh0st_text::journal::path_for(&data, &p);
    assert!(!j.exists());
    d.wait(2100);
    assert!(j.exists(), "written after two seconds");
    // Undone back to the file as saved: nothing left to keep.
    d.keys("ctrl+z");
    d.pause();
    assert!(!j.exists());
}

#[test]
fn edits_to_a_file_changed_since_open_as_a_new_file() {
    let data = journal_dir("changed");
    let p = temp("moved.txt", b"base\n");
    let mut d = journaled(&p, &data);
    d.keys("type kept words");
    d.pause();
    drop(d);
    std::fs::write(&p, b"someone else wrote this\n").unwrap();
    let mut d = journaled(&p, &data);
    assert_eq!(d.dialog().map(|x| x.0), Some("Keep the unsaved edits?"));
    d.keys("enter");
    // The second file holds what was typed; save it somewhere.
    d.keys("ctrl+s");
    let target = data.join("rescued.txt");
    d.answer_pick(Some(vec![target.clone()]));
    d.wait(200);
    assert_eq!(std::fs::read(&target).unwrap(), b"kept words\n");
    assert_eq!(std::fs::read(&p).unwrap(), b"someone else wrote this\n");
}

#[test]
fn cr_lf_lines_stay_cr_lf_through_moves_edits_and_new_lines() {
    let p = temp("dos.txt", b"a\r\nb\r\nlast");
    let mut d = editing(&p);
    // Down, to the end of "b", type, then a new line and more.
    d.keys("fn+x\nctrl+e\ntype c\nenter\ntype d\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"a\r\nbc\r\nd\r\nlast");
    // Right at a line's end goes to the next line's start, past both.
    d.keys("ctrl+up\nctrl+e\nfn+c\ntype X\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"a\r\nXbc\r\nd\r\nlast");
    // Backspace takes the X; at the line's start, the whole CR LF.
    d.keys("backspace\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"a\r\nbc\r\nd\r\nlast");
    d.keys("backspace\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"abc\r\nd\r\nlast");
    // A new line at the end, after a line with no ending, is CR LF too.
    d.keys("ctrl+down\nenter\ntype e\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"abc\r\nd\r\nlast\r\ne");
}

#[test]
fn bytes_that_are_not_utf8_save_as_they_were() {
    let p = temp("raw.txt", b"\xff\xfe ok\n\xc3(\n");
    let mut d = editing(&p);
    d.keys("ctrl+e\ntype !\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"\xff\xfe ok!\n\xc3(\n");
    assert!(d.lint().is_empty());
}

#[test]
fn nothing_wakes_while_reading_or_editing_once_the_journal_is_written() {
    let p = temp("still.txt", b"one\ntwo\n");
    let opts = Options {
        data: Some(data()),
        ..Options::default()
    };
    let mut d = Driver::new(Editor::open(Some(&p), opts));
    d.wait(100);
    assert!(d.idle_wakes(600_000) <= 11, "View");
    d.keys("enter\ntype x");
    // The journal's one write, two seconds on; then nothing.
    d.wait(2_500);
    let wakes = d.idle_wakes(600_000);
    assert!(wakes <= 11, "Edit: {wakes}");
}

#[test]
fn low_memory_keeps_the_edits_and_the_screen() {
    let p = temp("lowmem.rs", b"fn main() {\n    let x = 1;\n}\n");
    let mut d = open(&p, KeyModel::Modeless);
    d.keys("type // a");
    d.wait(100);
    let before = d.frame().pixels().to_vec();
    d.low_memory(255).wait(100);
    assert_eq!(
        d.frame().pixels(),
        &before[..],
        "read again, drawn the same"
    );
    d.keys("ctrl+s").wait(100);
    assert_eq!(
        std::fs::read(&p).unwrap(),
        b"// afn main() {\n    let x = 1;\n}\n"
    );
}

#[test]
fn an_opened_file_goes_to_the_shared_recent_list() {
    let p = temp("recent.txt", b"hello\n");
    let d = open(&p, KeyModel::Modal);
    assert_eq!(d.recent().first(), Some(&p));
}

#[test]
fn a_save_as_that_fails_keeps_the_name_and_the_journal() {
    let data = journal_dir("saveas-fail");
    let p = temp("stays.txt", b"x\n");
    let mut d = journaled(&p, &data);
    d.keys("type a\nhelp\n8\nx\nenter");
    assert_eq!(d.picks().last().map(|s| s.mode), Some(PickMode::Save));
    d.answer_pick(Some(vec![data.join("no/such/folder/t.txt")]));
    d.wait(200);
    assert_eq!(d.title(), "stays.txt");
    d.pause();
    assert!(
        gh0st_text::journal::read(&data, &p).is_some(),
        "the edit is still kept for this file"
    );
    d.keys("ctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"ax\n");
}

#[test]
fn a_file_new_when_opened_keeps_a_journal_once_saved() {
    let data = journal_dir("new-named");
    let p = data.join("fresh.txt");
    let mut d = journaled(&p, &data);
    d.keys("type one\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"one");
    d.keys("type two");
    d.pause();
    let kept = gh0st_text::journal::read(&data, &p).expect("a journal");
    assert_eq!(kept.typed(), b"two\n");
}

#[test]
fn a_file_changed_while_behind_another_is_read_again() {
    let a = temp("behind.txt", b"mine\n");
    let b = temp("front.txt", b"other\n");
    let mut d = editing(&a);
    d.open(&[b.as_path()]);
    let theirs = |text: &[u8]| {
        let tmp = a.with_extension("new");
        std::fs::write(&tmp, text).unwrap();
        std::fs::rename(&tmp, &a).unwrap();
    };
    // Another program replaces it while it is not on screen.
    theirs(b"theirs\n");
    d.keys("ctrl+tab\ntype X\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&a).unwrap(), b"Xtheirs\n");
    // With edits of ours, it asks instead.
    d.keys("type Y\nctrl+tab");
    theirs(b"again\n");
    d.keys("ctrl+tab");
    assert_eq!(d.dialog().map(|x| x.0), Some("Changed on disk"));
}

#[test]
fn a_match_the_text_moved_from_is_not_replaced() {
    let p = temp("stale.py", b"x = 1\nx = 2\n");
    let mut d = editing(&p);
    d.keys("ctrl+f\ntype x\nenter");
    d.wait(100);
    // Ctrl K moves the text under the match, then Replace.
    d.keys("esc\nctrl+k\nctrl+r\ntype y\nenter");
    d.wait(100);
    d.keys("esc\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"# x = 1\nx = 2\n");
}

#[test]
fn the_line_index_reads_again_after_an_undo_it_could_not_follow() {
    let mut text = Vec::new();
    for c in *b"abc" {
        text.extend(std::iter::repeat_n(c, 700_000));
        text.push(b'\n');
    }
    text.extend_from_slice(b"end\n");
    let p = temp("reindex.txt", &text);
    let opts = Options {
        keys: Some(KeyModel::Modeless),
        data: Some(data()),
        index_budget: Some(16 << 10),
        ..Options::default()
    };
    let mut d = Driver::new(Editor::open(Some(&p), opts));
    // Over a megabyte out while the index has read little, then back once
    // it is done: the index has that part to read again.
    d.keys("ctrl+down\nshift+fn+l\nbackspace");
    d.wait(1000);
    d.keys("ctrl+z");
    d.wait(2000);
    d.keys("ctrl+g\ntype 4\nenter\ntype X\nctrl+s");
    d.wait(100);
    assert!(std::fs::read(&p).unwrap().ends_with(b"\nXend\n"));
}

#[test]
fn paste_with_nothing_copied_keeps_the_selection() {
    let p = temp("nopaste.txt", b"abc\n");
    let mut d = editing(&p);
    d.keys("shift+fn+c\nshift+fn+c\nctrl+v");
    assert_eq!(d.toast(), Some("Nothing copied"));
    assert!(d.status().is_none(), "the text is as it was");
}

#[test]
fn a_cut_that_cannot_read_its_text_keeps_it_and_the_clipboard() {
    let p = temp("cutshort.txt", &b"line 0001\n".repeat(100));
    let mut d = editing(&p);
    d.set_clipboard(b"before");
    d.keys("shift+fn+x\nshift+fn+x\nshift+fn+x");
    // Another program cuts the file short under it.
    std::fs::OpenOptions::new()
        .write(true)
        .open(&p)
        .unwrap()
        .set_len(15)
        .unwrap();
    d.low_memory(255);
    d.keys("ctrl+x");
    assert_eq!(d.clipboard(), Some(&b"before"[..]));
    assert!(d.status().is_none(), "nothing cut");
}

#[test]
fn comment_leaves_blank_cr_lf_lines_blank() {
    let p = temp("dos.py", b"a = 1\r\n\r\nb = 2\r\n");
    let mut d = editing(&p);
    d.keys("shift+fn+x\nshift+fn+x\nshift+fn+c\nctrl+k\nfn+c\ntype Z\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), b"# a = 1\r\n\r\n# b = 2Z\r\n");
}

#[test]
fn edits_that_no_longer_fit_wait_while_four_files_are_open() {
    let data = journal_dir("full");
    let p = temp("fourth.txt", b"base\n");
    let mut d = journaled(&p, &data);
    d.keys("type kept");
    d.pause();
    drop(d);
    std::fs::write(&p, b"changed\n").unwrap();
    let others: Vec<PathBuf> = ["full-a.txt", "full-b.txt", "full-c.txt"]
        .iter()
        .map(|n| temp(n, b"x\n"))
        .collect();
    let mut d = journaled(&others[0], &data);
    d.open(&[others[1].as_path(), others[2].as_path(), p.as_path()]);
    assert_eq!(d.dialog().map(|x| x.0), Some("Keep the unsaved edits?"));
    d.keys("enter");
    // No room for them: what is typed and saved now leaves the journal
    // as it was.
    d.keys("type new\nctrl+s");
    d.wait(100);
    d.keys("type more");
    d.pause();
    let kept = gh0st_text::journal::read(&data, &p).expect("still kept");
    assert_eq!(kept.typed(), b"kept\n");
}

#[test]
fn keys_deep_in_a_long_line_step_one_character_and_show_it() {
    let line = |mid: &[u8]| {
        let mut t = vec![b'a'; 499_999];
        t.extend_from_slice(mid);
        t.extend(std::iter::repeat_n(b'b', 500_000));
        t.push(b'\n');
        t
    };
    let p = temp("oneline.json", &line(b"aNEEDLE"));
    let mut d = editing(&p);
    d.keys("ctrl+f\ntype needle\nenter");
    d.wait(100);
    d.keys("esc");
    assert!(shows_cursor(&mut d), "scrolled to the match");
    // Backspace takes one byte, Right steps one character.
    d.keys("backspace\nfn+c\ntype X\nctrl+s");
    d.wait(100);
    assert_eq!(std::fs::read(&p).unwrap(), line(b"NXEEDLE"));
    // With wrap on, a long line scrolls sideways too.
    let mut d = wrapping(&p, true);
    d.keys("ctrl+f\ntype nxeedle\nenter");
    d.wait(100);
    d.keys("esc");
    assert!(shows_cursor(&mut d), "scrolled with wrap on");
    assert!(d.lint().is_empty());
}

/// Enter on the menu's Keys row opens both models. Picking the one set
/// changes nothing; the other is set and saved.
#[test]
fn a_keys_pick_sets_the_model() {
    let p = temp("keys.txt", b"x\n");
    let mut d = editing(&p);
    let saved = |d: &Driver| {
        gh0st_core::config::Config::load(&d.home().with_file_name("config.json"))
            .get_str("gh0st.text.keys")
            .map(str::to_string)
    };
    let keys_row = format!("help\n8\n{}enter", "fn+x\n".repeat(17));
    d.keys("help\n8").wait(50);
    assert!(d.menu_open());
    d.keys("esc\nesc").wait(50);
    d.keys(&keys_row).keys("1").wait(50);
    assert!(!d.menu_open());
    assert_eq!(saved(&d), None, "Always type was set");
    d.keys(&keys_row).keys("2").wait(50);
    assert_eq!(saved(&d).as_deref(), Some("modal"));
}
