//! A run of pages the user walks in order, as first-boot setup is.

use crate::page::{Cx, Page, Request};
use crate::ui::Ui;
use gh0st_core::i18n::{tr, tr_args};

type Maker = Box<dyn FnMut(&str) -> Option<Box<dyn Page>>>;

/// Pages the user walks through in order, one per step. `Steps` is a page
/// itself and opens one step at a time above it, so each step is an
/// ordinary page: its timers, jobs and dialogs end when it closes.
///
/// A step calls [`Cx::done`] to go on; Esc, or [`Cx::back`], goes to the
/// step before. Each step is made when it opens, from a maker that gets the
/// step's label for the top bar ("Setup 3 of 10"); return it from
/// [`Page::context`]. A maker that returns `None` is skipped, in whichever
/// direction the user is going: a step that applies only sometimes. Going
/// back makes the step again, so keep what it collected outside it.
///
/// Steps can come in parts, each numbered on its own: a tour, then the
/// settings ("Tour 2 of 7", then "Setup 1 of 8"). Steps in a part named ""
/// get an empty label.
///
/// Esc on the first step makes it again rather than leaving. After the last
/// step `Steps` closes itself as if done. In an app that can't close it
/// makes the last step again instead, so that step quits with [`Cx::quit`]
/// once its work is done.
///
/// ```
/// use gh0st_app::prelude::*;
///
/// struct Ask(String);
///
/// impl Page for Ask {
///     fn title(&self) -> &str { "Name" }
///     fn context(&self) -> Option<&str> { Some(&self.0) }
///     fn draw(&self, ui: &mut Ui) { ui.text("Press Enter.") }
///     fn key(&mut self, key: Key, cx: &mut Cx) {
///         if key == Key::Enter { cx.done() }
///     }
/// }
///
/// let synced = false;
/// let setup = Steps::new("Setup")
///     .step(|label| Ask(label.into()))
///     .optional(move |label| (!synced).then(|| Ask(label.into())))
///     .step(|label| Ask(label.into()));
/// # let _ = setup;
/// ```
pub struct Steps {
    parts: Vec<String>,
    /// Each step's maker and the part it is in.
    makers: Vec<(Maker, usize)>,
    at: usize,
    /// The first step that applies, once a search from the start found
    /// it: Esc there goes nowhere, so its bar shows no back arrow.
    first: Option<usize>,
    on_step: Option<Box<dyn FnMut(usize)>>,
}

impl Steps {
    /// Steps whose labels start with `name`: "Setup 3 of 10".
    pub fn new(name: &str) -> Steps {
        Steps {
            parts: vec![name.to_string()],
            makers: Vec::new(),
            at: 0,
            first: None,
            on_step: None,
        }
    }

    /// Starts a part: the steps added after this are numbered from 1 under
    /// `name`.
    pub fn part(mut self, name: &str) -> Steps {
        self.parts.push(name.to_string());
        self
    }

    fn add(mut self, make: Maker) -> Steps {
        let part = self.parts.len() - 1;
        self.makers.push((make, part));
        self
    }

    /// A step that always applies.
    pub fn step<P: Page + 'static>(self, mut make: impl FnMut(&str) -> P + 'static) -> Steps {
        self.add(Box::new(move |label| {
            Some(Box::new(make(label)) as Box<dyn Page>)
        }))
    }

    /// A step that applies when its maker returns a page.
    pub fn optional<P: Page + 'static>(
        self,
        mut make: impl FnMut(&str) -> Option<P> + 'static,
    ) -> Steps {
        self.add(Box::new(move |label| {
            make(label).map(|p| Box::new(p) as Box<dyn Page>)
        }))
    }

    /// Step `i`'s label: its part's name, its place in the part, the part's
    /// size.
    fn label(&self, i: usize) -> String {
        let part = self.makers[i].1;
        let name = &self.parts[part];
        if name.is_empty() {
            return String::new();
        }
        let first = self.makers.iter().position(|m| m.1 == part).unwrap_or(i);
        let n = self.makers.iter().filter(|m| m.1 == part).count();
        tr_args(
            "{name} {current} of {total}",
            &[
                ("{name}", tr(name)),
                ("{current}", &(i - first + 1).to_string()),
                ("{total}", &n.to_string()),
            ],
        )
    }

    /// Opens at step `i`, counting from 0, as when resuming after a power
    /// cut.
    pub fn from(mut self, i: usize) -> Steps {
        self.at = i;
        self
    }

    /// Hears each step's index as it opens, to save where the user is.
    pub fn on_step(mut self, f: impl FnMut(usize) + 'static) -> Steps {
        self.on_step = Some(Box::new(f));
        self
    }

    /// Opens the first step that applies from `i`, going forward or back.
    /// Back past the first step turns forward again from 0. Past the last,
    /// an app that can't close turns back to the last that applies.
    fn open(&mut self, i: isize, forward: bool, cx: &mut Cx) {
        let total = self.makers.len() as isize;
        let (mut i, mut forward) = (i.min(total), forward);
        let (mut front, mut end) = (false, false);
        // Searching forward from the start: what opens is the first step.
        let mut from_start = i <= 0 && forward;
        loop {
            if i < 0 {
                if front {
                    break;
                }
                (i, forward, front) = (0, true, true);
                from_start = true;
                continue;
            }
            if i >= total {
                if cx.s.closable || end {
                    break;
                }
                (i, forward, end) = (total - 1, false, true);
                continue;
            }
            let label = self.label(i as usize);
            if let Some(page) = (self.makers[i as usize].0)(&label) {
                self.at = i as usize;
                if from_start || i == 0 {
                    self.first = Some(self.at);
                }
                if let Some(f) = self.on_step.as_mut() {
                    f(self.at);
                }
                cx.s.requests.push(Request::Push(page));
                return;
            }
            i += if forward { 1 } else { -1 };
        }
        cx.done();
    }
}

impl Page for Steps {
    fn title(&self) -> &str {
        self.parts.last().map_or("", |name| tr(name))
    }

    /// A step is always on top, so this shows only between two of them.
    fn draw(&self, _: &mut Ui) {}

    /// Esc on the first step makes it again: no arrow there.
    fn back_over(&self) -> bool {
        self.first != Some(self.at)
    }

    fn start(&mut self, cx: &mut Cx) {
        self.open(self.at as isize, true, cx);
    }

    fn uncovered(&mut self, cx: &mut Cx) {
        let at = self.at as isize;
        if cx.s.done {
            self.open(at + 1, true, cx);
        } else {
            self.open(at - 1, false, cx);
        }
    }
}
