use super::{Dictionary, ranking::Ranking};

const BEAM: usize = 8;
const WORDS_PER_SPELLING: usize = 3;
const MAX_WORD_CODE: usize = 32;
const MAX_INITIALS: usize = 24;

#[derive(Clone, Default)]
struct Candidate<'a> {
    cost: i32,
    text: String,
    first_word: &'a str,
}

/// Compose the whole input from known words. At each byte boundary, retain
/// only the best few suffixes. Fewer words and higher dictionary ranks win.
pub(super) fn compose(
    code: &str,
    base: &Dictionary,
    completions: Option<&Dictionary>,
    model: Option<&Ranking>,
    context: &str,
) -> Vec<String> {
    decode(code, MAX_WORD_CODE, model, context, |spelling, last| {
        let allowed = spelling.len() > 1 || matches!(spelling, "a" | "e" | "o");
        let exact = if allowed { base.lookup(spelling) } else { "" };
        let partial = if last && allowed && exact.is_empty() {
            completions.map_or("", |d| d.lookup(spelling))
        } else {
            ""
        };
        (
            exact
                .split_terminator('\t')
                .take(WORDS_PER_SPELLING)
                .chain(partial.split_terminator('\t').take(WORDS_PER_SPELLING)),
            !partial.is_empty(),
        )
    })
}

pub(super) fn compose_initials(
    code: &str,
    initials: &Dictionary,
    model: Option<&Ranking>,
    context: &str,
) -> Vec<String> {
    if !(5..=MAX_INITIALS).contains(&code.len())
        || code.as_bytes().windows(2).all(|pair| pair[0] == pair[1])
    {
        return Vec::new();
    }
    // Only use known two- to four-syllable abbreviations. Single letters
    // would turn unrecognized input and misspellings into arbitrary text.
    decode(code, 4, model, context, |spelling, _| {
        (
            initials
                .lookup(spelling)
                .split_terminator('\t')
                .take(WORDS_PER_SPELLING),
            false,
        )
    })
}

fn decode<'a, 'code, I: Iterator<Item = &'a str>>(
    code: &'code str,
    max_word_code: usize,
    model: Option<&Ranking>,
    context: &str,
    words_for: impl Fn(&'code str, bool) -> (I, bool),
) -> Vec<String> {
    let mut best = vec![Vec::<Candidate>::new(); code.len() + 1];
    best[code.len()].push(Candidate::default());
    for start in (0..code.len()).rev() {
        let mut ranked = Vec::new();
        for end in start + 1..=code.len().min(start + max_word_code) {
            if best[end].is_empty() {
                continue;
            }
            let spelling = &code[start..end];
            let (items, partial) = words_for(spelling, end == code.len());
            for (rank, word) in items.enumerate() {
                let cost = 12
                    + rank as i32 * 3
                    + if partial { 14 } else { 0 }
                    + model.map_or(0, |m| {
                        m.cost(word)
                            - if start == 0 {
                                m.context_bonus(context, word)
                            } else {
                                0
                            }
                    });
                for rest in &best[end] {
                    let mut text = String::with_capacity(word.len() + rest.text.len());
                    text.push_str(word);
                    text.push_str(&rest.text);
                    ranked.push(Candidate {
                        cost: cost + rest.cost
                            - model.map_or(0, |m| m.pair_bonus(word, rest.first_word)),
                        text,
                        first_word: word,
                    });
                }
            }
        }
        ranked.sort_by_key(|candidate| candidate.cost);
        for candidate in ranked {
            if !best[start].iter().any(|saved| saved.text == candidate.text) {
                best[start].push(candidate);
            }
            if best[start].len() == BEAM {
                break;
            }
        }
    }
    std::mem::take(&mut best[0])
        .into_iter()
        .map(|c| c.text)
        .collect()
}
