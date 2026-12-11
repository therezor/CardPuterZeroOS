use std::fs::{self, DirBuilder, File};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const KEEP: usize = 512;
const MAX_BYTES: u64 = 128 * 1024;

#[derive(Default)]
pub(super) struct History {
    entries: Vec<Selection>,
}

struct Selection {
    code: String,
    word: String,
    count: u16,
}

impl History {
    pub(super) fn load(home: &Path) -> Self {
        let path = gh0st_core::pinyin::history(home);
        let mut text = String::new();
        if File::open(path)
            .and_then(|file| file.take(MAX_BYTES).read_to_string(&mut text))
            .is_err()
        {
            return Self::default();
        }
        let entries = text
            .lines()
            .filter_map(|line| {
                let (code, rest) = line.split_once('\t')?;
                let (count, word) = rest.split_once('\t')?;
                Some(Selection {
                    code: code.into(),
                    word: word.into(),
                    count: count.parse().ok()?,
                })
            })
            .take(KEEP)
            .collect();
        Self { entries }
    }

    pub(super) fn score(&self, code: &str, word: &str) -> (u16, usize) {
        self.entries
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.code == code && entry.word == word)
            .map_or((0, 0), |(index, entry)| (entry.count, KEEP - index))
    }
}

fn lock(home: &Path) -> io::Result<(PathBuf, File)> {
    let path = gh0st_core::pinyin::history(home);
    if let Some(dir) = path.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path.with_extension("lock"))?;
    lock.try_lock().map_err(io::Error::from)?;
    Ok((path, lock))
}

pub(super) fn record(home: &Path, code: &str, word: &str) -> io::Result<()> {
    // Only a committed candidate reaches here. Literal typing and password
    // fields never write to the history.
    let (path, _lock) = lock(home)?;
    let mut history = History::load(home);
    let previous = history
        .entries
        .iter()
        .position(|entry| entry.code == code && entry.word == word)
        .map_or(0, |index| history.entries.remove(index).count);
    history.entries.insert(
        0,
        Selection {
            code: code.into(),
            word: word.into(),
            count: previous.saturating_add(1),
        },
    );
    let mut text = String::new();
    use std::fmt::Write;
    for entry in history.entries.iter().take(KEEP) {
        let _ = writeln!(text, "{}\t{}\t{}", entry.code, entry.count, entry.word);
    }
    gh0st_core::config::write_atomic(&path, text.as_bytes())
}

pub(crate) fn clear(home: &Path) -> io::Result<()> {
    let (path, _lock) = lock(home)?;
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}
