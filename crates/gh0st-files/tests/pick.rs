//! Files as the file chooser: what it hands back for each kind of question.

use gh0st_app::secret::Keyring;
use gh0st_app::testing::Driver;
use gh0st_files::app::{Files, Options, Picker};
use gh0st_files::fake::Fake;
use gh0st_files::pick::{Filter, Mode, Pattern, Spec};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

type Answer = Rc<RefCell<Option<Option<Vec<PathBuf>>>>>;

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn home(name: &str) -> Home {
    let d = std::env::temp_dir().join(format!("gh0st-files-pick-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for f in [
        "Music/a.flac",
        "Music/b.flac",
        "Music/notes.txt",
        "Docs/plan.md",
    ] {
        let p = d.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"x").unwrap();
    }
    Home(d)
}

fn chooser(h: &Home, spec: Spec) -> (Driver, Answer) {
    chooser_with(h, spec, gh0st_files::drives::Drives::none())
}

fn chooser_with(h: &Home, spec: Spec, drives: gh0st_files::drives::Drives) -> (Driver, Answer) {
    let answer: Answer = Rc::new(RefCell::new(None));
    let a = answer.clone();
    let page = Files::with(Options {
        home: h.0.clone(),
        data: Some(h.0.join(".data")),
        engine: Box::new(Fake::new()),
        keyring: Keyring::over(None),
        drives,
        pick: Some(Picker {
            spec,
            done: Box::new(move |p, _| *a.borrow_mut() = Some(p)),
        }),
    });
    let mut d = Driver::new(page);
    d.frame();
    (d, answer)
}

fn keys(d: &mut Driver, script: &str) {
    for line in script.lines() {
        d.keys(line);
        d.frame();
    }
}

fn sound() -> Filter {
    Filter {
        name: "Sound".into(),
        patterns: vec![Pattern::Mime("audio/*".into())],
    }
}

#[test]
fn open_picks_the_file_under_the_cursor_and_hides_other_types() {
    let h = home("one");
    let mut spec = Spec::new(Mode::Open, "Media");
    spec.filters = vec![sound()];
    spec.filter = Some(0);
    let (mut d, answer) = chooser(&h, spec);
    // Docs, Music: Music holds a.flac, b.flac; notes.txt is hidden.
    keys(&mut d, "x\nenter\nx\nenter");
    assert_eq!(*answer.borrow(), Some(Some(vec![h.0.join("Music/b.flac")])));
    assert!(d.quit());
}

#[test]
fn a_drive_shows_beside_the_card_and_picks_from_it() {
    use gh0st_files::drives::{DriveRow, Drives};
    let h = home("drive");
    let point = h.0.join("media/KINGSTON");
    std::fs::create_dir_all(&point).unwrap();
    std::fs::write(point.join("song.flac"), b"x").unwrap();
    let rows = vec![DriveRow {
        name: "KINGSTON".into(),
        point: point.clone(),
        disk: "sda".into(),
        read_only: false,
        free: None,
    }];
    let mut fds = [0; 2];
    // SAFETY: pipe(2) fills a two-int array.
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    let drives = Drives::fake(Rc::new(RefCell::new(rows)), fds[0], Vec::new());
    let (mut d, answer) = chooser_with(&h, Spec::new(Mode::Open, "Media"), drives);
    // Up to Places: Home, Card, KINGSTON.
    keys(&mut d, "left\nx\nx\nenter\nenter");
    assert_eq!(*answer.borrow(), Some(Some(vec![point.join("song.flac")])));
}

#[test]
fn open_many_picks_the_marks() {
    let h = home("many");
    let mut spec = Spec::new(Mode::Open, "Media");
    spec.multiple = true;
    let (mut d, answer) = chooser(&h, spec);
    keys(&mut d, "x\nenter\nspace\nspace\nenter");
    let got = answer.borrow().clone().unwrap().unwrap();
    assert_eq!(got, [h.0.join("Music/a.flac"), h.0.join("Music/b.flac")]);
}

fn save_in_docs(h: &Home, name: &str) -> (Driver, Answer) {
    let mut spec = Spec::new(Mode::Save, "Text");
    spec.name = name.into();
    spec.folder = Some(h.0.join("Docs"));
    chooser(h, spec)
}

#[test]
fn save_starts_on_save_here_and_enter_asks_the_name() {
    let h = home("save");
    let (mut d, answer) = save_in_docs(&h, "new.txt");
    assert_eq!(d.dialog(), None, "the folders come first");
    keys(&mut d, "enter");
    assert_eq!(d.dialog(), Some(("Save as", None)));
    keys(&mut d, "enter");
    assert_eq!(*answer.borrow(), Some(Some(vec![h.0.join("Docs/new.txt")])));
    assert!(d.quit());
}

#[test]
fn the_name_can_change_and_esc_goes_back_to_the_folders() {
    let h = home("save-esc");
    let (mut d, answer) = save_in_docs(&h, "new.txt");
    keys(&mut d, "enter\n2\nenter");
    assert_eq!(
        *answer.borrow(),
        Some(Some(vec![h.0.join("Docs/new.txt2")]))
    );

    let (mut d, answer) = save_in_docs(&h, "new.txt");
    keys(&mut d, "enter\nesc");
    assert_eq!(d.dialog(), None);
    assert!(answer.borrow().is_none(), "back to the folders");
    keys(&mut d, "7\nenter");
    assert_eq!(*answer.borrow(), Some(Some(vec![h.0.join("Docs/new.txt")])));
}

#[test]
fn save_here_heads_every_folder() {
    let h = home("save-here");
    let mut spec = Spec::new(Mode::Save, "Text");
    spec.name = "new.txt".into();
    let (mut d, answer) = chooser(&h, spec);
    // Home: Save here, .., Docs, Music. Into Music, then Save here.
    keys(&mut d, "x\nx\nx\nenter");
    assert!(d.title().contains("Music"));
    keys(&mut d, "f\nf\nf\nf\nenter\nenter");
    assert_eq!(
        *answer.borrow(),
        Some(Some(vec![h.0.join("Music/new.txt")]))
    );
}

#[test]
fn folder_mode_shows_folders_and_chooses_the_one_you_are_in() {
    let h = home("folder");
    let (mut d, answer) = chooser(&h, Spec::new(Mode::Folder, "Media"));
    keys(&mut d, "x\nenter");
    assert!(answer.borrow().is_none(), "Enter goes in");
    keys(&mut d, "7");
    assert_eq!(*answer.borrow(), Some(Some(vec![h.0.join("Music")])));
}

#[test]
fn one_esc_where_the_chooser_opened_gives_up() {
    let h = home("esc-top");
    let (mut d, answer) = chooser(&h, Spec::new(Mode::Open, "Text"));
    keys(&mut d, "esc");
    assert_eq!(*answer.borrow(), Some(None));
    assert!(d.quit());
}

#[test]
fn esc_below_the_start_goes_up_and_then_gives_up() {
    let h = home("esc-up");
    let mut spec = Spec::new(Mode::Open, "Media");
    spec.multiple = true;
    let (mut d, answer) = chooser(&h, spec);
    // Music, a mark: Esc clears the mark, then goes up, then gives up.
    keys(&mut d, "x\nenter\nspace\nesc");
    assert!(d.title().contains("Music"));
    keys(&mut d, "esc");
    assert!(!d.title().contains("Music"));
    assert!(answer.borrow().is_none());
    keys(&mut d, "esc");
    assert_eq!(*answer.borrow(), Some(None));
}

#[test]
fn esc_at_places_gives_up() {
    let h = home("esc-places");
    let (mut d, answer) = chooser(&h, Spec::new(Mode::Open, "Text"));
    keys(&mut d, "left");
    assert!(answer.borrow().is_none(), "Left goes up from the start");
    keys(&mut d, "esc");
    assert_eq!(*answer.borrow(), Some(None));
}

#[test]
fn cancel_on_5_gives_up_in_every_mode() {
    let h = home("cancel");
    for mode in [Mode::Open, Mode::Save, Mode::Folder] {
        let (mut d, answer) = chooser(&h, Spec::new(mode, "Text"));
        keys(&mut d, "5");
        assert_eq!(*answer.borrow(), Some(None), "{mode:?}");
        assert!(d.quit());
    }
    // At Places too.
    let (mut d, answer) = chooser(&h, Spec::new(Mode::Open, "Text"));
    keys(&mut d, "left\n5");
    assert_eq!(*answer.borrow(), Some(None));
}

#[test]
fn open_on_7_picks_the_file_not_a_folder() {
    let h = home("open-7");
    let (mut d, answer) = chooser(&h, Spec::new(Mode::Open, "Media"));
    keys(&mut d, "7");
    assert!(answer.borrow().is_none(), "Docs is a folder");
    keys(&mut d, "x\nenter\n7");
    assert_eq!(*answer.borrow(), Some(Some(vec![h.0.join("Music/a.flac")])));
}

#[test]
fn the_chooser_is_one_pane_tab_and_the_other_side_are_not_there() {
    let h = home("one-pane");
    let (mut d, answer) = chooser(&h, Spec::new(Mode::Open, "Text"));
    // Into Docs, then Tab: still Docs, and Enter picks from it.
    keys(&mut d, "enter\ntab\nenter");
    assert_eq!(*answer.borrow(), Some(Some(vec![h.0.join("Docs/plan.md")])));
}

#[test]
fn recent_files_of_the_asked_type_are_a_place_to_pick_from() {
    let h = home("recent");
    let mut spec = Spec::new(Mode::Open, "Media");
    spec.filters = vec![sound()];
    spec.filter = Some(0);
    let (mut d, answer) = chooser(&h, spec);
    let home = d.home().to_path_buf();
    for (f, mime) in [
        ("Music/a.flac", "audio/flac"),
        ("Music/notes.txt", "text/plain"),
    ] {
        gh0st_core::recent::add(&home, &h.0.join(f), mime, "x", "x %u").unwrap();
    }
    // Up to Places: Home, Card, Recent. notes.txt isn't sound: a.flac heads it.
    keys(&mut d, "left\nx\nx\nenter");
    assert_eq!(d.title(), "Recent");
    keys(&mut d, "enter");
    assert_eq!(*answer.borrow(), Some(Some(vec![h.0.join("Music/a.flac")])));
}

#[test]
fn mark_all_in_the_chooser_marks_files_not_folders() {
    let h = home("all");
    std::fs::create_dir_all(h.0.join("Music/live")).unwrap();
    let mut spec = Spec::new(Mode::Open, "Media");
    spec.multiple = true;
    let (mut d, answer) = chooser(&h, spec);
    // Music, mark all, then Enter on a file: the cursor walks down to one.
    keys(&mut d, "x\nenter\na");
    for _ in 0..4 {
        if answer.borrow().is_some() {
            break;
        }
        keys(&mut d, "x\nenter");
    }
    let got = answer.borrow().clone().unwrap().unwrap();
    assert_eq!(
        got,
        [
            h.0.join("Music/a.flac"),
            h.0.join("Music/b.flac"),
            h.0.join("Music/notes.txt")
        ]
    );
}

#[test]
fn save_refuses_a_folders_name() {
    let h = home("save-dir");
    let mut spec = Spec::new(Mode::Save, "Text");
    spec.name = "Music".into();
    let (mut d, answer) = chooser(&h, spec);
    keys(&mut d, "enter\nenter");
    assert_eq!(
        d.dialog(),
        Some(("Save as", Some("A folder has that name")))
    );
    assert!(answer.borrow().is_none());
}
