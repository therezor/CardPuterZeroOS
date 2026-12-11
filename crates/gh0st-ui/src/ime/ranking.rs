use super::{Dictionary, dictionary_path, read_dictionary};
use std::sync::OnceLock;

pub(super) struct Ranking(Dictionary);

pub(super) fn model() -> Option<&'static Ranking> {
    static MODEL: OnceLock<Option<Ranking>> = OnceLock::new();
    MODEL
        .get_or_init(|| {
            read_dictionary(dictionary_path().with_file_name("pinyin-ranking.tsv")).map(Ranking)
        })
        .as_ref()
}

impl Ranking {
    pub(super) fn cost(&self, word: &str) -> i32 {
        let mut fields = self.0.lookup(word).split('\t');
        24 - fields
            .next()
            .and_then(|score| score.parse::<i32>().ok())
            .unwrap_or(10)
            .min(24)
    }

    fn pairs(&self, word: &str) -> impl Iterator<Item = (&str, i32)> {
        let mut fields = self.0.lookup(word).split_terminator('\t').skip(1);
        std::iter::from_fn(move || {
            let next = fields.next()?;
            let score = fields.next()?.parse().ok()?;
            Some((next, score))
        })
    }

    pub(super) fn pair_bonus(&self, left: &str, right: &str) -> i32 {
        self.pairs(left)
            .find_map(|(next, score)| (next == right).then_some((score - 3).clamp(0, 10)))
            .unwrap_or(0)
    }

    pub(super) fn context_bonus(&self, context: &str, word: &str) -> i32 {
        self.context_keys(context)
            .map(|left| self.pair_bonus(left, word))
            .max()
            .unwrap_or(0)
    }

    pub(super) fn following(&self, context: &str) -> Vec<String> {
        self.context_keys(context)
            .find_map(|left| {
                let list: Vec<_> = self.pairs(left).map(|(word, _)| word.into()).collect();
                (!list.is_empty()).then_some(list)
            })
            .unwrap_or_default()
    }

    fn context_keys<'a>(&self, context: &'a str) -> impl Iterator<Item = &'a str> {
        let mut tails: Vec<_> = context
            .char_indices()
            .rev()
            .take(3)
            .map(|(start, _)| start)
            .collect();
        if tails.last() == Some(&0) {
            tails.pop();
        }
        std::iter::once(context).chain(tails.into_iter().rev().map(|start| &context[start..]))
    }
}
