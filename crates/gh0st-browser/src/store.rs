//! What the browser remembers: pages visited and bookmarks, each a small
//! text file in the app's data, one page a line, readable by the user
//! alone.

use crate::address::{host, is_web, short};
use crate::proto::{Sites, esc, unesc};
use crate::tabs::Tab;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const VISITS_MAX: usize = 500;
const TITLE_MAX: usize = 200;
/// Longer addresses are data, not places.
const URL_MAX: usize = 2000;
/// Sites in a list: it goes to the helper in one packet.
const SITES_MAX: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visit {
    pub url: String,
    pub title: String,
    pub times: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub url: String,
    pub title: String,
}

/// A row under the address field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub url: String,
    pub title: String,
    pub marked: bool,
}

#[derive(Default)]
pub struct Store {
    dir: Option<PathBuf>,
    /// Newest first.
    visits: Vec<Visit>,
    marks: Vec<Mark>,
    /// A list for each of [`Sites::ALL`].
    sites: [Vec<String>; Sites::ALL.len()],
}

/// The file a list of sites is in.
fn sites_file(l: Sites) -> &'static str {
    match l {
        Sites::Phone => "sites-phone",
        Sites::Wide => "sites-wide",
        Sites::Lite => "sites-lite",
        Sites::Ads => "sites-ads",
    }
}

/// Puts a site in a list, or takes it out.
pub fn list_site(all: &mut Vec<String>, site: &str, on: bool) {
    all.retain(|s| s != site);
    if on && !site.is_empty() {
        all.insert(0, site.to_string());
        all.truncate(SITES_MAX);
    }
}

fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

fn write(file: &Path, text: &str) {
    let tmp = file.with_extension("tmp");
    let done = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&tmp, file));
    if let Err(e) = done {
        eprintln!("gh0st-browser: {}: {e}", file.display());
    }
}

impl Store {
    /// Kept in memory only: tests, and a run with no data folder.
    pub fn none() -> Store {
        Store::default()
    }

    pub fn load(dir: PathBuf) -> Store {
        let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap_or_default();
        let visits = read("history")
            .lines()
            .filter_map(|l| {
                let mut f = l.split('\t');
                Some(Visit {
                    times: f.next()?.parse().ok()?,
                    url: unesc(f.next()?),
                    title: unesc(f.next()?),
                })
            })
            .filter(|v| is_web(&v.url))
            .take(VISITS_MAX)
            .collect();
        let marks = read("bookmarks")
            .lines()
            .filter_map(|l| {
                let (u, t) = l.split_once('\t')?;
                Some(Mark {
                    url: unesc(u),
                    title: unesc(t),
                })
            })
            .filter(|m| is_web(&m.url))
            .collect();
        let sites = Sites::ALL.map(|l| {
            let all = read(sites_file(l));
            all.lines().map(unesc).take(SITES_MAX).collect()
        });
        Store {
            dir: Some(dir),
            visits,
            marks,
            sites,
        }
    }

    /// The tabs of the last run. Private ones were never written.
    pub fn tabs(&self) -> Vec<Tab> {
        let text = self
            .dir
            .as_ref()
            .and_then(|d| std::fs::read_to_string(d.join("tabs")).ok())
            .unwrap_or_default();
        text.lines()
            .filter_map(|l| {
                let mut f = l.split('\t');
                Some(Tab {
                    id: f.next()?.parse().ok()?,
                    url: unesc(f.next()?),
                    title: unesc(f.next()?),
                    private: false,
                })
            })
            .filter(|t| is_web(&t.url))
            .collect()
    }

    pub fn save_tabs(&self, tabs: &[Tab]) {
        if let Some(d) = &self.dir {
            let text: String = tabs
                .iter()
                .filter(|t| !t.private && is_web(&t.url) && t.url.len() <= URL_MAX)
                .map(|t| {
                    let title = cut(&t.title, TITLE_MAX);
                    format!("{}\t{}\t{}\n", t.id, esc(&t.url), esc(&title))
                })
                .collect();
            write(&d.join("tabs"), &text);
        }
    }

    pub fn sites(&self, l: Sites) -> &[String] {
        &self.sites[l as usize]
    }

    pub fn set_site(&mut self, l: Sites, site: &str, on: bool) {
        let all = &mut self.sites[l as usize];
        list_site(all, site, on);
        if let Some(d) = &self.dir {
            let text: String = all.iter().map(|s| esc(s) + "\n").collect();
            write(&d.join(sites_file(l)), &text);
        }
    }

    fn save_visits(&self) {
        if let Some(d) = &self.dir {
            let text: String = self
                .visits
                .iter()
                .map(|v| format!("{}\t{}\t{}\n", v.times, esc(&v.url), esc(&v.title)))
                .collect();
            write(&d.join("history"), &text);
        }
    }

    fn save_marks(&self) {
        if let Some(d) = &self.dir {
            let text: String = self
                .marks
                .iter()
                .map(|m| format!("{}\t{}\n", esc(&m.url), esc(&m.title)))
                .collect();
            write(&d.join("bookmarks"), &text);
        }
    }

    /// A page finished loading: it goes to the top.
    pub fn visited(&mut self, url: &str, title: &str) {
        if !is_web(url) || url.len() > URL_MAX {
            return;
        }
        let was = self.visits.iter().position(|v| v.url == url);
        let times = was.map_or(0, |i| self.visits.remove(i).times);
        self.visits.insert(
            0,
            Visit {
                url: url.to_string(),
                title: cut(title, TITLE_MAX),
                times: times.saturating_add(1),
            },
        );
        self.visits.truncate(VISITS_MAX);
        self.save_visits();
    }

    pub fn visits(&self) -> &[Visit] {
        &self.visits
    }

    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    pub fn forget(&mut self, url: &str) {
        self.visits.retain(|v| v.url != url);
        self.save_visits();
    }

    pub fn forget_all(&mut self) {
        self.visits.clear();
        self.save_visits();
    }

    pub fn is_marked(&self, url: &str) -> bool {
        self.marks.iter().any(|m| m.url == url)
    }

    /// Bookmarks a page, or takes its bookmark away. True when it is one
    /// now.
    pub fn mark(&mut self, url: &str, title: &str) -> bool {
        let was = self.is_marked(url);
        if was {
            self.marks.retain(|m| m.url != url);
        } else if is_web(url) && url.len() <= URL_MAX {
            let title = if title.is_empty() { host(url) } else { title };
            self.marks.insert(
                0,
                Mark {
                    url: url.to_string(),
                    title: cut(title, TITLE_MAX),
                },
            );
        }
        self.save_marks();
        !was
    }

    /// The pages `typed` may mean, best first: every bookmark, then the
    /// newest visits, while nothing is typed.
    pub fn find(&self, typed: &str, max: usize) -> Vec<Hit> {
        let words: Vec<String> = typed
            .to_lowercase()
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let mut found: Vec<(u32, Hit)> = Vec::new();
        let marks = self.marks.iter().map(|m| (&m.url, &m.title, 0, true));
        let visits = self
            .visits
            .iter()
            .filter(|v| !self.is_marked(&v.url))
            .map(|v| (&v.url, &v.title, v.times, false));
        for (url, title, times, marked) in marks.chain(visits) {
            let Some(s) = score(url, title, &words) else {
                continue;
            };
            // A page opened often beats one opened once, inside a rank.
            let s = s * 100 + if marked { 0 } else { 90 - times.min(80) };
            found.push((
                s,
                Hit {
                    url: url.clone(),
                    title: title.clone(),
                    marked,
                },
            ));
        }
        if !words.is_empty() {
            found.sort_by_key(|(s, _)| *s);
        }
        found.into_iter().take(max).map(|(_, h)| h).collect()
    }
}

/// How well every word matches, lower is better: the site's name from its
/// start, a word's start in the title, then anywhere.
fn score(url: &str, title: &str, words: &[String]) -> Option<u32> {
    let site = short(url).to_lowercase();
    let title = title.to_lowercase();
    let mut worst = 0;
    for w in words {
        let s = if site.starts_with(w.as_str()) {
            0
        } else if title.split_whitespace().any(|t| t.starts_with(w.as_str())) {
            1
        } else if site.contains(w.as_str()) || title.contains(w.as_str()) {
            2
        } else {
            return None;
        };
        worst = worst.max(s);
    }
    Some(worst)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("gh0st-browser-store-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn what_is_kept_comes_back() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("back");
        let mut s = Store::load(d.clone());
        s.visited("https://a.org/", "A\ttab\nline");
        s.visited("https://b.org/", "B");
        s.visited("https://a.org/", "A again");
        s.visited("about:blank", "no");
        assert!(s.mark("https://b.org/", ""));
        let s = Store::load(d.clone());
        assert_eq!(s.visits().len(), 2);
        assert_eq!(s.visits()[0].title, "A again");
        assert_eq!(s.visits()[0].times, 2);
        assert_eq!(s.marks()[0].title, "b.org");
        let m = std::fs::metadata(d.join("history")).unwrap().permissions();
        assert_eq!(m.mode() & 0o777, 0o600);
    }

    #[test]
    fn tabs_and_sites_come_back_but_private_ones() {
        let d = dir("tabs");
        let mut s = Store::load(d.clone());
        let tab = |id, url: &str, private| Tab {
            id,
            url: url.into(),
            title: "T\tt".into(),
            private,
        };
        s.save_tabs(&[
            tab(1, "https://a.org/", false),
            tab(2, "https://secret.org/", true),
            tab(3, "", false),
        ]);
        s.set_site(Sites::Phone, "b.org", true);
        s.set_site(Sites::Phone, "a.org", true);
        s.set_site(Sites::Phone, "b.org", false);
        s.set_site(Sites::Lite, "b.org", true);
        let s = Store::load(d.clone());
        assert_eq!(s.tabs(), [tab(1, "https://a.org/", false)]);
        assert_eq!(s.sites(Sites::Phone), ["a.org"]);
        assert_eq!(s.sites(Sites::Lite), ["b.org"]);
        assert!(s.sites(Sites::Ads).is_empty());
        let raw = std::fs::read_to_string(d.join("tabs")).unwrap();
        assert!(!raw.contains("secret"));
    }

    #[test]
    fn a_second_mark_takes_it_away() {
        let mut s = Store::none();
        assert!(s.mark("https://a.org/", "A"));
        assert!(!s.mark("https://a.org/", "A"));
        assert!(s.marks().is_empty());
    }

    #[test]
    fn the_site_typed_comes_first() {
        let mut s = Store::none();
        s.visited("https://news.site.org/wiki", "About wiki pages");
        s.visited("https://wikipedia.org/", "Wikipedia");
        s.visited("https://other.org/", "Nothing");
        let f = s.find("wiki", 8);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].url, "https://wikipedia.org/");
        assert!(s.find("wiki zzz", 8).is_empty());
        assert_eq!(s.find("", 2).len(), 2);
    }

    #[test]
    fn history_stops_growing() {
        let mut s = Store::none();
        for i in 0..VISITS_MAX + 20 {
            s.visited(&format!("https://a.org/{i}"), "x");
        }
        assert_eq!(s.visits().len(), VISITS_MAX);
        s.forget_all();
        assert!(s.visits().is_empty());
    }
}
