//! The tabs: their list, and going from one to another.

use super::{Browser, Doc, View};
use crate::address;
use crate::proto::Cmd;
use gh0st_app::prelude::*;

impl Browser {
    pub(super) fn show_tabs(&mut self, cx: &mut Cx) {
        self.halt(cx);
        self.view = View::Tabs;
        self.list = List::new();
        self.list.set_len(self.tabs.all().len());
        self.list.select(self.tabs.at());
    }

    pub(super) fn tabs_key(&mut self, key: Key, cx: &mut Cx) {
        match key {
            Key::Enter => {
                let i = self.list.selected();
                self.go_to_tab(i, cx);
            }
            Key::Delete | Key::Backspace => self.close_tab(self.list.selected(), cx),
            _ => {
                self.list.key(key);
            }
        }
    }

    /// The tab's page, as it was left. The one before keeps its place.
    pub(super) fn go_to_tab(&mut self, i: usize, cx: &mut Cx) {
        if i == self.tabs.at() {
            self.show_page(cx);
            return;
        }
        let from = self.tabs.now().id;
        self.tabs.go(i);
        self.tab_changed(from, cx);
    }

    fn tab_changed(&mut self, from: u32, cx: &mut Cx) {
        let t = self.tabs.now().clone();
        self.leave_page(cx);
        self.doc = Doc {
            url: t.url.clone(),
            title: t.title.clone(),
            asleep: true,
            ..Doc::default()
        };
        if t.url.is_empty() {
            // Nothing to show: the helper changes tabs when there is.
            self.from = Some(self.from.unwrap_or(from));
            self.go(cx);
        } else {
            self.from = Some(self.from.unwrap_or(from));
            self.show_page(cx);
        }
        self.store.save_tabs(self.tabs.all());
    }

    pub(super) fn new_tab(&mut self, private: bool, url: Option<&str>, cx: &mut Cx) {
        if self.tabs.full() {
            cx.toast("Close a tab first");
            return;
        }
        let i = self.tabs.add(private);
        if let Some(u) = url {
            let from = self.tabs.now().id;
            self.tabs.go(i);
            self.tabs.now_mut().url = u.to_string();
            self.tab_changed(from, cx);
        } else {
            self.go_to_tab(i, cx);
        }
    }

    pub(super) fn close_tab(&mut self, i: usize, cx: &mut Cx) {
        let front = i == self.tabs.at();
        let Some(gone) = self.tabs.close(i) else {
            return;
        };
        self.send(Cmd::Shut(gone.id));
        if front {
            self.leave_page(cx);
            let t = self.tabs.now().clone();
            self.doc = Doc {
                url: t.url,
                title: t.title,
                asleep: true,
                ..Doc::default()
            };
            self.from = Some(gone.id);
        }
        self.store.save_tabs(self.tabs.all());
        let at = self.list.selected();
        self.list.set_len(self.tabs.all().len());
        self.list.select(at.min(self.tabs.all().len() - 1));
    }

    /// To the page of the current tab: loaded again if it isn't live.
    pub(super) fn show_page(&mut self, cx: &mut Cx) {
        if self.doc.url.is_empty() {
            self.go(cx);
        } else if self.doc.asleep {
            let u = self.doc.url.clone();
            self.wake(&u, cx);
        } else {
            self.view = View::Web;
        }
    }

    /// Makes the current tab the helper's, at `url` when it kept nothing.
    fn wake(&mut self, url: &str, cx: &mut Cx) {
        self.start_helper(cx);
        self.view = View::Web;
        self.show_bars(true);
        let t = self.tabs.now();
        let (to, private) = (t.id, t.private);
        let from = self.from.take().unwrap_or(0);
        self.doc.asleep = false;
        self.doc.fail = None;
        self.doc.crashed = None;
        let sent = self.send(Cmd::Tab {
            from,
            to,
            private,
            url: url.to_string(),
        });
        self.doc.load = sent.then_some(0);
    }

    /// What the page left on the screen goes with it.
    fn leave_page(&mut self, cx: &mut Cx) {
        self.halt(cx);
        self.typing = None;
        self.spot = None;
        self.finding = None;
        self.keys = false;
        self.forget_jumps();
        self.asks.forget();
    }

    pub(super) fn draw_tabs(&self, ui: &mut Ui) {
        let rows: Vec<Row> = self
            .tabs
            .all()
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let name = match (t.title.as_str(), t.url.as_str()) {
                    ("", "") => "New tab",
                    ("", u) => address::short(u),
                    (t, _) => t,
                };
                let icon = match () {
                    _ if t.private => "eye-off",
                    _ if i == self.tabs.at() => "check",
                    _ => "globe",
                };
                Row::info(name, address::site(&t.url)).icon(icon).plain()
            })
            .collect();
        ui.list(&self.list, &rows);
    }
}
