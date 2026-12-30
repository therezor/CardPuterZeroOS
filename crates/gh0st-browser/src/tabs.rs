//! The open tabs. One is live in the helper; the rest are an address, a
//! title and what the helper kept of them.

/// Each open tab costs a file, not memory: this is for the list's sake.
pub const MOST: usize = 20;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Tab {
    pub id: u32,
    /// Empty before its first page.
    pub url: String,
    pub title: String,
    /// Shares nothing with the others, and is never written down.
    pub private: bool,
}

pub struct Tabs {
    all: Vec<Tab>,
    at: usize,
    last: u32,
}

impl Default for Tabs {
    fn default() -> Tabs {
        Tabs::from(Vec::new())
    }
}

impl Tabs {
    /// The tabs of the last run, or one empty tab.
    pub fn from(saved: Vec<Tab>) -> Tabs {
        let last = saved.iter().map(|t| t.id).max().unwrap_or(0);
        let mut t = Tabs {
            all: saved,
            at: 0,
            last,
        };
        t.all.truncate(MOST);
        if t.all.is_empty() {
            t.add(false);
        }
        t
    }

    pub fn all(&self) -> &[Tab] {
        &self.all
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn now(&self) -> &Tab {
        &self.all[self.at]
    }

    pub fn now_mut(&mut self) -> &mut Tab {
        &mut self.all[self.at]
    }

    pub fn full(&self) -> bool {
        self.all.len() >= MOST
    }

    /// A new empty tab after the current one. Says where.
    pub fn add(&mut self, private: bool) -> usize {
        self.last += 1;
        let i = (self.at + 1).min(self.all.len());
        self.all.insert(
            i,
            Tab {
                id: self.last,
                private,
                ..Tab::default()
            },
        );
        i
    }

    pub fn go(&mut self, i: usize) {
        self.at = i.min(self.all.len() - 1);
    }

    /// Takes tab `i` away. The current one closing makes its neighbour
    /// current; the last one leaves an empty tab.
    pub fn close(&mut self, i: usize) -> Option<Tab> {
        if i >= self.all.len() {
            return None;
        }
        let gone = self.all.remove(i);
        if self.all.is_empty() {
            self.at = 0;
            self.add(false);
        } else if i < self.at || self.at == self.all.len() {
            self.at -= 1;
        }
        Some(gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(t: &Tabs) -> Vec<u32> {
        t.all().iter().map(|t| t.id).collect()
    }

    #[test]
    fn there_is_always_one() {
        let mut t = Tabs::default();
        let first = t.now().id;
        assert_eq!(t.close(0).unwrap().id, first);
        assert_eq!(t.all().len(), 1);
        assert_ne!(t.now().id, first);
        assert!(t.close(5).is_none());
    }

    #[test]
    fn closing_keeps_the_one_in_front() {
        let mut t = Tabs::default();
        for _ in 0..3 {
            let i = t.add(false);
            t.go(i);
        }
        assert_eq!(ids(&t), [1, 2, 3, 4]);
        t.go(2);
        t.close(0);
        assert_eq!(t.now().id, 3);
        t.close(1);
        assert_eq!(t.now().id, 4, "its neighbour comes to the front");
        t.close(1);
        assert_eq!(t.now().id, 2);
    }

    #[test]
    fn new_ids_never_repeat() {
        let saved = [7, 3].map(|id| Tab {
            id,
            ..Tab::default()
        });
        let mut t = Tabs::from(saved.to_vec());
        t.add(true);
        assert_eq!(ids(&t), [7, 8, 3]);
    }
}
