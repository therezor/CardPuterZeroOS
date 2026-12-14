use super::{Dictionary, ranking::Ranking};
use std::collections::HashMap;

/// Try a single missing, repeated, swapped or mistyped key after exact
/// spelling, initials, completion and segmentation have all failed.
pub(super) fn candidates(
    spelling: &str,
    base: &Dictionary,
    model: Option<&Ranking>,
) -> Vec<String> {
    if !(4..=20).contains(&spelling.len()) || !spelling.bytes().all(|c| c.is_ascii_lowercase()) {
        return Vec::new();
    }
    let mut found = HashMap::new();
    let mut offer = |edit: &[u8], penalty: i32| {
        let code = std::str::from_utf8(edit).expect("Pinyin codes are ASCII");
        let words = base.lookup(code).split_terminator('\t').take(3);
        for (rank, word) in words.enumerate() {
            let cost = penalty + rank as i32 * 3 + model.map_or(0, |m| m.cost(word));
            found
                .entry(word)
                .and_modify(|old: &mut i32| *old = (*old).min(cost))
                .or_insert(cost);
        }
    };
    let mut edit = spelling.as_bytes().to_vec();
    for index in 0..edit.len() {
        if index + 1 < edit.len() && edit[index] != edit[index + 1] {
            edit.swap(index, index + 1);
            offer(&edit, 0);
            edit.swap(index, index + 1);
        }
        let removed = edit.remove(index);
        let repeated = edit.get(index) == Some(&removed)
            || index.checked_sub(1).and_then(|i| edit.get(i)) == Some(&removed);
        offer(&edit, if repeated { 0 } else { 6 });
        edit.insert(index, removed);
        for adjacent in neighbors(removed) {
            edit[index] = adjacent;
            offer(&edit, 6);
        }
        edit[index] = removed;
    }
    for index in 0..=edit.len() {
        edit.insert(index, b'a');
        for letter in b'a'..=b'z' {
            edit[index] = letter;
            offer(&edit, 8);
        }
        edit.remove(index);
    }
    let mut ranked: Vec<_> = found.into_iter().collect();
    ranked.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(b.0)));
    ranked
        .into_iter()
        .take(10)
        .map(|(word, _)| word.into())
        .collect()
}

fn neighbors(key: u8) -> impl Iterator<Item = u8> {
    const ROWS: [&[u8]; 3] = [b"qwertyuiop", b"asdfghjkl", b"zxcvbnm"];
    let (row, column) = ROWS
        .iter()
        .enumerate()
        .find_map(|(row, keys)| {
            keys.iter()
                .position(|&letter| letter == key)
                .map(|col| (row, col))
        })
        .expect("Pinyin keys are lower-case letters");
    ROWS.into_iter()
        .enumerate()
        .filter(move |(r, _)| r.abs_diff(row) <= 1)
        .flat_map(move |(_, keys)| {
            keys.iter()
                .copied()
                .skip(column.saturating_sub(1))
                .take(if column == 0 { 2 } else { 3 })
        })
        .filter(move |&letter| letter != key)
}
