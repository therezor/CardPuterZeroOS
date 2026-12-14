//! The bar and the app menu on the TV, live: their layer surfaces, what
//! they show now, and what a click or a key on them asks for. `bar.rs`
//! draws; `real.rs` does what is asked.
//!
//! The menu is an overlay surface that takes the keyboard while open, over
//! a clear catcher: a click anywhere off the menu lands on the catcher and
//! closes it, the Apps button's included.
//!
//! The menu is where the keyboard reaches everything the bar does:
//! typing finds an app, Tab moves a column, and its Windows column
//! switches windows and floats, fills or closes the focused one.
//!
//! A window filling the TV covers the bar. While one does, a clear strip
//! one pixel high lies along the top edge: the pointer touching it lifts
//! the bar over the window, and leaving the bar lets it sink again.

use crate::bar::{
    self, Act, Bar, Group, Item, List, Menu, Part, Pick, Status, Task, Win, WsButton,
};
use crate::tree::{Layout as Tiling, Tree};
use crate::tv::Window;
use gh0st_ui::canvas::Canvas;
use gh0st_ui::color::Color;
use gh0st_ui::theme::{TV, Theme};
use gh0st_wayland::{Change, Client, Keys, Layer, LayerSpec, Pointer, SurfaceId, anchor};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
const KEY_ESC: u16 = 1;
const KEY_BACKSPACE: u16 = 14;
const KEY_TAB: u16 = 15;
const KEY_ENTER: u16 = 28;
const KEY_UP: u16 = 103;
const KEY_LEFT: u16 = 105;
const KEY_RIGHT: u16 = 106;
const KEY_DOWN: u16 = 108;

/// What the bar or menu asks the TV to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// Open the app menu, or close it.
    Menu,
    Focus(Win),
    Close(Win),
    Float(Win),
    Fullscreen(Win),
    MoveTo(Win, i32),
    Workspace(i32),
    /// The next layout: side by side, stacked, tabbed.
    LayoutNext,
    Layout(Tiling),
    /// Lock the device, and with it the TV.
    Lock,
    Open(Pick),
}

impl From<Act> for Ask {
    fn from(a: Act) -> Ask {
        match a {
            Act::Float(w) => Ask::Float(w),
            Act::Fullscreen(w) => Ask::Fullscreen(w),
            Act::MoveTo(w, n) => Ask::MoveTo(w, n),
            Act::Close(w) => Ask::Close(w),
            Act::Layout(l) => Ask::Layout(l),
            Act::Lock => Ask::Lock,
            Act::Stop => Ask::Open(Pick::Stop),
        }
    }
}

/// How long an app may take to show its window before the bar stops
/// saying it is opening.
const OPENING_MS: u64 = 20_000;

/// The character a key types into the search, by its Linux code on a US
/// keymap: letters, digits, space and the hyphen.
fn typed(code: u16) -> Option<char> {
    const ROWS: [(u16, &str); 4] = [
        (2, "1234567890-"),
        (16, "qwertyuiop"),
        (30, "asdfghjkl"),
        (44, "zxcvbnm"),
    ];
    if code == 57 {
        return Some(' ');
    }
    ROWS.iter().find_map(|&(first, row)| {
        let i = code.checked_sub(first)? as usize;
        row.chars().nth(i)
    })
}

/// A surface of ours and the picture for it.
struct Surface {
    id: SurfaceId,
    canvas: Option<Canvas>,
    /// Drawn since the surface last took a frame.
    dirty: bool,
}

impl Surface {
    fn new(id: SurfaceId) -> Surface {
        Surface {
            id,
            canvas: None,
            dirty: true,
        }
    }
}

struct Open {
    surface: Surface,
    catcher: Option<SurfaceId>,
    menu: Menu,
}

/// A small menu open under a bar button.
struct Popup {
    surface: Surface,
    catcher: Option<SurfaceId>,
    list: List,
}

pub struct TopBar {
    theme: Theme,
    bar: Surface,
    model: Bar,
    menu: Option<Open>,
    /// The screen's height, once the bar knows it: the menu's room.
    screen_h: i32,
    /// The strip along the top edge, while a window fills the TV.
    edge: Option<SurfaceId>,
    /// The bar is over the full-screen window now.
    raised: bool,
    /// Apps asked to open, and when, until a window comes for each.
    opening: Vec<(String, u64)>,
    /// Every window there was at the last count, for telling new ones.
    known: Vec<Win>,
    popup: Option<Popup>,
    /// Where the pointer is across the menu, for the wheel.
    menu_x: i32,
}

fn open_bar(c: &mut Client) -> Option<SurfaceId> {
    let spec = LayerSpec {
        namespace: "gh0st-bar",
        layer: Layer::Top,
        anchor: anchor::TOP | anchor::LEFT | anchor::RIGHT,
        width: 0,
        height: TV.bar_h as u32,
        exclusive: TV.bar_h,
        margin: [0; 4],
        keys: Keys::None,
    };
    c.open_layer(&spec).ok()
}

/// RGB565 to XRGB8888, pixel for pixel.
pub fn widen(src: &[Color], dst: &mut [u32]) {
    for (d, &p) in dst.iter_mut().zip(src) {
        let r = ((p >> 11) & 0x1f) as u32;
        let g = ((p >> 5) & 0x3f) as u32;
        let b = (p & 0x1f) as u32;
        *d = ((r << 3 | r >> 2) << 16) | ((g << 2 | g >> 4) << 8) | (b << 3 | b >> 2);
    }
}

impl TopBar {
    /// Opens the bar across the top of the TV, keeping its strip clear of
    /// windows. None if the session has no layer shell.
    pub fn open(c: &mut Client, theme: Theme, screen_h: i32) -> Option<TopBar> {
        if !c.can_make_layers() {
            return None;
        }
        let id = open_bar(c)?;
        Some(TopBar {
            theme,
            bar: Surface::new(id),
            model: Bar::new(0),
            menu: None,
            screen_h,
            edge: None,
            raised: false,
            opening: Vec::new(),
            known: Vec::new(),
            popup: None,
            menu_x: 0,
        })
    }

    /// Whether `id` is the bar, the menu or its catcher.
    pub fn owns(&self, id: SurfaceId) -> bool {
        id == self.bar.id
            || self.edge == Some(id)
            || self
                .popup
                .as_ref()
                .is_some_and(|p| p.surface.id == id || p.catcher == Some(id))
            || self
                .menu
                .as_ref()
                .is_some_and(|m| m.surface.id == id || m.catcher == Some(id))
    }

    pub fn menu_id(&self) -> Option<SurfaceId> {
        self.menu.as_ref().map(|m| m.surface.id)
    }

    /// The windows from Wayland's list, while sway's IPC is down: all of
    /// them, by handle.
    pub fn set_windows(&mut self, c: &mut Client, windows: &[Window]) {
        let tasks: Vec<Task> = windows
            .iter()
            .map(|w| Task {
                id: Win::Handle(w.id),
                title: if w.title.is_empty() {
                    w.app_id.clone()
                } else {
                    w.title.clone()
                },
                app_id: w.app_id.clone(),
                focused: w.activated,
                fullscreen: w.fullscreen,
                floating: false,
                urgent: false,
            })
            .collect();
        let all: Vec<Win> = tasks.iter().map(|t| t.id).collect();
        // No IPC: no workspaces or layout to offer.
        self.model.layout = None;
        self.model.workspaces.clear();
        self.take_tasks(c, tasks, all);
    }

    /// The windows from sway's tree: those on the workspace shown.
    pub fn set_tree(&mut self, c: &mut Client, tree: &Tree) {
        let tasks: Vec<Task> = tree
            .here()
            .map(|w| Task {
                id: Win::Con(w.id),
                title: if w.title.is_empty() {
                    w.app_id.clone()
                } else {
                    w.title.clone()
                },
                app_id: w.app_id.clone(),
                focused: w.focused,
                fullscreen: w.fullscreen,
                floating: w.floating,
                urgent: w.urgent,
            })
            .collect();
        let all: Vec<Win> = tree.windows.iter().map(|w| Win::Con(w.id)).collect();
        let ws: Vec<WsButton> = tree
            .workspaces
            .iter()
            .map(|w| WsButton {
                num: w.num,
                windows: w.windows > 0,
                urgent: w.urgent,
            })
            .collect();
        if ws != self.model.workspaces
            || self.model.current != tree.current
            || self.model.layout != Some(tree.layout)
        {
            self.model.workspaces = ws;
            self.model.current = tree.current;
            self.model.layout = Some(tree.layout);
            self.bar.dirty = true;
        }
        self.take_tasks(c, tasks, all);
    }

    /// Where the device's keys go now, for the bar's marker.
    pub fn set_keys_on_tv(&mut self, on: Option<bool>) {
        if self.model.keys_on_tv != on {
            self.model.keys_on_tv = on;
            self.bar.dirty = true;
        }
    }

    /// Opens a small menu under `from`, closing any other.
    fn open_popup(&mut self, c: &mut Client, from: Part, list: List) {
        self.close_menu(c);
        self.close_popup(c);
        let (w, h) = list.size();
        let at = self.model.rect_of(from).unwrap_or_default();
        // Under the button, held to the TV's right edge when it would pass.
        let (anchor, margin) = if at.x + w <= self.model.width - TV.gap {
            (anchor::TOP | anchor::LEFT, [TV.gap, 0, 0, at.x])
        } else {
            let right = (self.model.width - at.right()).max(TV.gap);
            (anchor::TOP | anchor::RIGHT, [TV.gap, right, 0, 0])
        };
        let catcher = if c.can_catch() {
            c.open_catcher("gh0st-popup-catcher").ok()
        } else {
            None
        };
        let spec = LayerSpec {
            namespace: "gh0st-popup",
            layer: Layer::Overlay,
            anchor,
            width: w as u32,
            height: h as u32,
            exclusive: 0,
            margin,
            keys: Keys::Exclusive,
        };
        match c.open_layer(&spec) {
            Ok(id) => {
                self.popup = Some(Popup {
                    surface: Surface::new(id),
                    catcher,
                    list,
                });
                self.model.popup = Some(from);
                self.bar.dirty = true;
            }
            Err(_) => {
                if let Some(k) = catcher {
                    let _ = c.close_window(k);
                }
            }
        }
        self.draw(c);
    }

    pub fn close_popup(&mut self, c: &mut Client) {
        if let Some(p) = self.popup.take() {
            let _ = c.close_window(p.surface.id);
            if let Some(k) = p.catcher {
                let _ = c.close_window(k);
            }
            self.model.popup = None;
            self.bar.dirty = true;
        }
    }

    /// The focused window's menu, from the keyboard: under its button, or
    /// under Apps when the button isn't shown.
    pub fn window_menu(&mut self, c: &mut Client) {
        let Some(task) = self.model.focused().cloned() else {
            return;
        };
        let from = if self.model.rect_of(Part::Task(task.id)).is_some() {
            Part::Task(task.id)
        } else {
            Part::Apps
        };
        let list = bar::window_menu(&task, self.model.current, self.model.layout.is_some());
        self.open_popup(c, from, list);
    }

    fn popup_id(&self) -> Option<SurfaceId> {
        self.popup.as_ref().map(|p| p.surface.id)
    }

    /// `all` is every window, on any workspace.
    fn take_tasks(&mut self, c: &mut Client, tasks: Vec<Task>, all: Vec<Win>) {
        // Each new window answers the oldest app still opening.
        let new = all.iter().filter(|id| !self.known.contains(id)).count();
        self.known = all;
        let done = new.min(self.opening.len());
        if done > 0 {
            self.opening.drain(..done);
            self.sync_opening();
        }
        if tasks != self.model.tasks {
            self.model.tasks = tasks;
            self.model.hover = None;
            self.bar.dirty = true;
        }
        let full = self.model.tasks.iter().any(|t| t.fullscreen);
        match (full, self.edge) {
            (true, None) if c.can_catch() => {
                let spec = LayerSpec {
                    namespace: "gh0st-bar-edge",
                    layer: Layer::Overlay,
                    anchor: anchor::TOP | anchor::LEFT | anchor::RIGHT,
                    width: 0,
                    height: 1,
                    exclusive: -1,
                    margin: [0; 4],
                    keys: Keys::None,
                };
                self.edge = c.open_clear(&spec).ok();
            }
            (false, Some(e)) => {
                let _ = c.close_window(e);
                self.edge = None;
                self.sink(c);
            }
            _ => {}
        }
    }

    /// Over the full-screen window, while the pointer is on the bar.
    fn lift(&mut self, c: &mut Client) {
        if !self.raised && c.set_layer(self.bar.id, Layer::Overlay).is_ok() {
            self.raised = true;
        }
    }

    fn sink(&mut self, c: &mut Client) {
        if self.raised && c.set_layer(self.bar.id, Layer::Top).is_ok() {
            self.raised = false;
        }
    }

    /// An app was asked to open: the bar says so until its window comes.
    pub fn opening(&mut self, label: &str) {
        self.opening
            .push((label.to_string(), gh0st_core::rt::now_ms()));
        self.sync_opening();
    }

    /// Forgets apps that never showed a window.
    pub fn expire(&mut self) {
        let now = gh0st_core::rt::now_ms();
        let before = self.opening.len();
        self.opening.retain(|(_, at)| now < at + OPENING_MS);
        if self.opening.len() != before {
            self.sync_opening();
        }
    }

    fn sync_opening(&mut self) {
        self.model.opening = self.opening.iter().map(|(l, _)| l.clone()).collect();
        self.bar.dirty = true;
    }

    /// The Windows column: each window, then what the bar's controls do to
    /// the focused one.
    fn windows_group(&self) -> Option<Group> {
        use gh0st_core::i18n::tr;

        if self.model.tasks.is_empty() {
            return None;
        }
        let mut items: Vec<Item> = self
            .model
            .tasks
            .iter()
            .map(|t| Item {
                label: if t.title.is_empty() {
                    tr("Window").into()
                } else {
                    t.title.clone()
                },
                icon: crate::menu::icon_for(&t.app_id, "").into(),
                pick: Pick::Window(t.id),
            })
            .collect();
        if let Some(f) = self.model.tasks.iter().find(|t| t.focused) {
            let full = if f.fullscreen {
                ("Leave full screen", "minimize")
            } else {
                ("Full screen", "maximize")
            };
            items.push(Item {
                label: tr("Float or tile").into(),
                icon: "copy".into(),
                pick: Pick::Float,
            });
            items.push(Item {
                label: tr(full.0).into(),
                icon: full.1.into(),
                pick: Pick::Fullscreen,
            });
            items.push(Item {
                label: tr("Close window").into(),
                icon: "x".into(),
                pick: Pick::CloseWindow,
            });
        }
        Some(Group {
            title: "Windows",
            items,
            folded: true,
        })
    }

    /// What a menu row asks of the TV.
    fn ask_for(&self, p: Pick) -> Option<Ask> {
        let focused = self.model.tasks.iter().find(|t| t.focused).map(|t| t.id);
        match p {
            Pick::Window(id) => Some(Ask::Focus(id)),
            Pick::Float => focused.map(Ask::Float),
            Pick::Fullscreen => focused.map(Ask::Fullscreen),
            Pick::CloseWindow => focused.map(Ask::Close),
            other => Some(Ask::Open(other)),
        }
    }

    pub fn set_status(&mut self, s: Status) {
        if s != self.model.status {
            self.model.status = s;
            self.bar.dirty = true;
        }
    }

    /// Opens the menu, or closes it if open.
    pub fn toggle_menu(&mut self, c: &mut Client, mut groups: Vec<Group>) {
        if self.menu.is_some() {
            self.close_menu(c);
            return;
        }
        self.close_popup(c);
        groups.extend(self.windows_group());
        let max_h = (self.screen_h - TV.bar_h - 2 * TV.gap).max(TV.menu_row * 4);
        let menu = Menu::new(groups, max_h);
        let (w, h) = menu.size();
        let catcher = if c.can_catch() {
            c.open_catcher("gh0st-menu-catcher").ok()
        } else {
            None
        };
        let spec = LayerSpec {
            namespace: "gh0st-menu",
            layer: Layer::Overlay,
            anchor: anchor::TOP | anchor::LEFT,
            width: w as u32,
            height: h as u32,
            exclusive: 0,
            // Below the bar already: sway keeps its strip clear of it.
            margin: [TV.gap, 0, 0, TV.gap],
            keys: Keys::Exclusive,
        };
        match c.open_layer(&spec) {
            Ok(id) => {
                self.menu = Some(Open {
                    surface: Surface::new(id),
                    catcher,
                    menu,
                });
                self.model.menu_open = true;
                self.bar.dirty = true;
            }
            Err(_) => {
                if let Some(k) = catcher {
                    let _ = c.close_window(k);
                }
            }
        }
    }

    /// Opens group `g`'s submenu beside the menu, which grows to hold it.
    fn unfold(&mut self, c: &mut Client, g: usize) {
        if let Some(m) = self.menu.as_mut() {
            m.menu.open_sub(g);
            m.surface.dirty = true;
        }
        self.fit_menu(c);
    }

    /// Asks for the menu's surface at the size its rows need now.
    fn fit_menu(&mut self, c: &mut Client) {
        let Some(m) = self.menu.as_ref() else {
            return;
        };
        let (w, h) = m.menu.size();
        if c.surface_size(m.surface.id) != Some((w as u32, h as u32)) {
            let _ = c.resize_layer(m.surface.id, w as u32, h as u32);
        }
    }

    pub fn close_menu(&mut self, c: &mut Client) {
        if let Some(m) = self.menu.take() {
            let _ = c.close_window(m.surface.id);
            if let Some(k) = m.catcher {
                let _ = c.close_window(k);
            }
            self.model.menu_open = false;
            self.bar.dirty = true;
        }
    }

    /// One of our surfaces changed; None if it isn't ours. Draws what the
    /// change made stale.
    pub fn change(&mut self, c: &mut Client, ch: &Change) -> Option<Vec<Ask>> {
        let mut asks = Vec::new();
        match *ch {
            Change::WindowReady(id) if id == self.bar.id => {
                if let Some((w, _)) = c.surface_size(id) {
                    self.model.width = w as i32;
                    self.bar.canvas = Some(Canvas::new(w as i32, TV.bar_h));
                    self.bar.dirty = true;
                }
            }
            Change::WindowReady(id) if self.menu_id() == Some(id) => {
                if let (Some(m), Some((w, h))) = (self.menu.as_mut(), c.surface_size(id)) {
                    m.surface.canvas = Some(Canvas::new(w as i32, h as i32));
                    m.surface.dirty = true;
                }
            }
            Change::WindowReady(id) if self.popup_id() == Some(id) => {
                if let (Some(p), Some((w, h))) = (self.popup.as_mut(), c.surface_size(id)) {
                    p.surface.canvas = Some(Canvas::new(w as i32, h as i32));
                    p.surface.dirty = true;
                }
            }
            Change::WindowReady(id) | Change::WindowFree(id) if self.owns(id) => {}
            Change::WindowClosed(id) if self.popup_id() == Some(id) => self.close_popup(c),
            Change::WindowClosed(id) if self.menu_id() == Some(id) => self.close_menu(c),
            // The output went, an HDMI replug: the bar comes back.
            Change::WindowClosed(id) if id == self.bar.id => {
                let _ = c.close_window(id);
                if let Some(n) = open_bar(c) {
                    self.bar = Surface::new(n);
                }
            }
            Change::Pointer(id, Pointer::Enter { .. }) if self.edge == Some(id) => self.lift(c),
            Change::Pointer(id, Pointer::Leave)
                if id == self.bar.id && self.menu.is_none() && self.popup.is_none() =>
            {
                self.bar_pointer(c, Pointer::Leave, &mut asks);
                self.sink(c);
            }
            Change::Pointer(id, p) if id == self.bar.id => self.bar_pointer(c, p, &mut asks),
            Change::Pointer(id, p) if self.popup_id() == Some(id) => {
                self.popup_pointer(c, p, &mut asks)
            }
            Change::Pointer(id, p) if self.menu_id() == Some(id) => {
                self.menu_pointer(c, p, &mut asks)
            }
            Change::Pointer(id, Pointer::Button { down: true, .. }) if self.owns(id) => {
                // A catcher: a click off the menu.
                self.close_menu(c);
                self.close_popup(c);
            }
            Change::Pointer(id, _) if self.owns(id) => {}
            Change::WindowFocus(id, _) if self.owns(id) => {}
            _ => return None,
        }
        self.draw(c);
        Some(asks)
    }

    /// A key while the menu has the keyboard. False if it hasn't.
    pub fn key(&mut self, c: &mut Client, code: u16, down: bool, asks: &mut Vec<Ask>) -> bool {
        if let Some(p) = self.popup.as_mut() {
            if down {
                match code {
                    KEY_UP => p.list.step(-1),
                    KEY_DOWN => p.list.step(1),
                    KEY_ENTER => {
                        asks.extend(p.list.act(p.list.selected).map(Ask::from));
                        self.close_popup(c);
                    }
                    KEY_ESC => self.close_popup(c),
                    _ => {}
                }
                if let Some(p) = self.popup.as_mut() {
                    p.surface.dirty = true;
                }
                self.draw(c);
            }
            return true;
        }
        let Some(m) = self.menu.as_mut() else {
            return false;
        };
        if !down {
            return true;
        }
        match code {
            KEY_UP => m.menu.step(-1),
            KEY_DOWN => m.menu.step(1),
            KEY_LEFT => m.menu.column(-1, false),
            KEY_RIGHT => m.menu.column(1, false),
            KEY_TAB => m.menu.column(1, true),
            KEY_BACKSPACE => m.menu.backspace(),
            KEY_ENTER => {
                let pick = m.menu.pick(m.menu.selected);
                // Enter on nothing found keeps the menu, to type again.
                match pick {
                    Some(Pick::Unfold(g)) => self.unfold(c, g),
                    Some(p) => {
                        asks.extend(self.ask_for(p));
                        self.close_menu(c);
                    }
                    None => {}
                }
            }
            // Esc clears what was typed first, leaves a submenu next,
            // then closes.
            KEY_ESC if !m.menu.query.is_empty() => m.menu.clear(),
            KEY_ESC if m.menu.selected >= bar::SUB => m.menu.column(-1, false),
            KEY_ESC => self.close_menu(c),
            _ => match typed(code) {
                Some(ch) => m.menu.type_char(ch),
                None => return true,
            },
        }
        // A search may find a folded group's rows, past the menu's size.
        self.fit_menu(c);
        if let Some(m) = self.menu.as_mut() {
            m.surface.dirty = true;
        }
        self.draw(c);
        true
    }

    fn bar_pointer(&mut self, c: &mut Client, p: Pointer, asks: &mut Vec<Ask>) {
        match p {
            Pointer::Enter { x, y } | Pointer::Motion { x, y } => {
                let hover = self.model.hit(x as i32, y as i32);
                if hover != self.model.hover {
                    self.model.hover = hover;
                    self.bar.dirty = true;
                }
            }
            Pointer::Leave => {
                if self.model.hover.take().is_some() {
                    self.bar.dirty = true;
                }
            }
            Pointer::Scroll(v) => {
                if matches!(self.model.hover, Some(Part::Task(_) | Part::CloseTask(_))) {
                    let step = if v > 0.0 { 1 } else { -1 };
                    asks.extend(self.model.next_task(step).map(Ask::Focus));
                }
            }
            Pointer::Button { button, down: true } => match (self.model.hover, button) {
                (Some(Part::Apps), BTN_LEFT) => asks.push(Ask::Menu),
                (Some(Part::Ws(n)), BTN_LEFT) => asks.push(Ask::Workspace(n)),
                (Some(Part::Layout), BTN_LEFT) => asks.push(Ask::LayoutNext),
                (Some(Part::Layout), BTN_RIGHT) => {
                    if let Some(l) = self.model.layout {
                        self.open_popup(c, Part::Layout, bar::layout_menu(l));
                    }
                }
                (Some(Part::Task(id)), BTN_RIGHT) => {
                    if let Some(t) = self.model.tasks.iter().find(|t| t.id == id).cloned() {
                        let ws = self.model.layout.is_some();
                        let list = bar::window_menu(&t, self.model.current, ws);
                        self.open_popup(c, Part::Task(id), list);
                    }
                }
                (Some(Part::Clock), BTN_LEFT) => {
                    let list = bar::date_menu(&gh0st_core::rt::date_text());
                    self.open_popup(c, Part::Clock, list);
                }
                (Some(Part::Power), BTN_LEFT) => {
                    self.open_popup(c, Part::Power, bar::power_menu());
                }
                (Some(Part::Task(id)), BTN_LEFT) => asks.push(Ask::Focus(id)),
                (Some(Part::Task(id) | Part::CloseTask(id)), BTN_MIDDLE)
                | (Some(Part::CloseTask(id)), BTN_LEFT) => asks.push(Ask::Close(id)),
                _ => {}
            },
            _ => {}
        }
    }

    fn popup_pointer(&mut self, c: &mut Client, p: Pointer, asks: &mut Vec<Ask>) {
        let Some(m) = self.popup.as_mut() else {
            return;
        };
        match p {
            Pointer::Enter { x, y } | Pointer::Motion { x, y } => {
                let hover = m.list.hit(x as i32, y as i32);
                if hover != m.list.hover {
                    m.list.hover = hover;
                    if let Some(h) = hover.filter(|&h| m.list.act(h).is_some()) {
                        m.list.selected = h;
                    }
                    m.surface.dirty = true;
                }
            }
            Pointer::Leave => {
                if m.list.hover.take().is_some() {
                    m.surface.dirty = true;
                }
            }
            Pointer::Button {
                button: BTN_LEFT,
                down: true,
            } => {
                if let Some(a) = m.list.hover.and_then(|i| m.list.act(i)) {
                    asks.push(a.into());
                    self.close_popup(c);
                }
            }
            _ => {}
        }
    }

    fn menu_pointer(&mut self, c: &mut Client, p: Pointer, asks: &mut Vec<Ask>) {
        let Some(m) = self.menu.as_mut() else {
            return;
        };
        match p {
            Pointer::Enter { x, y } | Pointer::Motion { x, y } => {
                self.menu_x = x as i32;
                let hover = m.menu.hit(x as i32, y as i32);
                if hover != m.menu.hover {
                    m.menu.hover = hover;
                    if let Some(h) = hover {
                        m.menu.selected = h;
                    }
                    m.surface.dirty = true;
                    // Over a submenu's row: it opens beside the menu.
                    if let Some(Pick::Unfold(g)) = hover.and_then(|h| m.menu.pick(h)) {
                        self.unfold(c, g);
                    }
                }
            }
            Pointer::Scroll(v) => {
                let rows = if v > 0.0 { 1 } else { -1 };
                m.menu.scroll(self.menu_x, rows);
                m.surface.dirty = true;
            }
            Pointer::Leave => {
                if m.menu.hover.take().is_some() {
                    m.surface.dirty = true;
                }
            }
            Pointer::Button {
                button: BTN_LEFT,
                down: true,
            } => match m.menu.hover.and_then(|i| m.menu.pick(i)) {
                Some(Pick::Unfold(g)) => self.unfold(c, g),
                Some(pick) => {
                    asks.extend(self.ask_for(pick));
                    self.close_menu(c);
                }
                None => {}
            },
            _ => {}
        }
    }

    /// Draws what is stale into the surfaces that can take a frame.
    pub fn draw(&mut self, c: &mut Client) {
        let theme = self.theme;
        if self.bar.dirty
            && let Some(canvas) = self.bar.canvas.as_mut()
            && let Some(frame) = c.window_frame(self.bar.id)
        {
            self.model.draw(canvas, &theme);
            widen(canvas.pixels(), frame);
            if c.present(self.bar.id, 0..TV.bar_h as u32).is_ok() {
                self.bar.dirty = false;
            }
        }
        if let Some(p) = self.popup.as_mut()
            && p.surface.dirty
            && let Some(canvas) = p.surface.canvas.as_mut()
            && let Some(frame) = c.window_frame(p.surface.id)
        {
            p.list.draw(canvas, &theme);
            widen(canvas.pixels(), frame);
            let h = canvas.height() as u32;
            if c.present(p.surface.id, 0..h).is_ok() {
                p.surface.dirty = false;
            }
        }
        if let Some(m) = self.menu.as_mut()
            && m.surface.dirty
            && let Some(canvas) = m.surface.canvas.as_mut()
            && let Some(frame) = c.window_frame(m.surface.id)
        {
            m.menu.draw(canvas, &theme);
            widen(canvas.pixels(), frame);
            let h = canvas.height() as u32;
            if c.present(m.surface.id, 0..h).is_ok() {
                m.surface.dirty = false;
            }
        }
        let _ = c.send_now();
    }
}

/// The bar's status from the device: the clock, the battery, the network
/// and Bluetooth, as its own top bar shows them.
pub fn status(h24: bool) -> Status {
    let battery = gh0st_core::battery::find(std::path::Path::new("/sys/class/power_supply"))
        .and_then(|d| gh0st_core::battery::sample(&d))
        .map(|r| (r.percent, r.charging));
    Status {
        clock: gh0st_core::rt::clock_text(h24).0,
        battery,
        net: gh0st_core::status::network(
            std::path::Path::new("/sys/class/net"),
            std::path::Path::new("/proc/net/wireless"),
        ),
        bluetooth: gh0st_core::status::bluetooth(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_type_their_us_characters() {
        assert_eq!(typed(30), Some('a'));
        assert_eq!(typed(25), Some('p'));
        assert_eq!(typed(11), Some('0'));
        assert_eq!(typed(12), Some('-'));
        assert_eq!(typed(50), Some('m'));
        assert_eq!(typed(57), Some(' '));
        assert_eq!(typed(28), None, "Enter types nothing");
        assert_eq!(typed(26), None);
    }

    #[test]
    fn widening_keeps_the_ends_of_each_channel() {
        let mut out = [0u32; 3];
        widen(&[0xffff, 0x0000, 0xf800], &mut out);
        assert_eq!(out, [0x00ff_ffff, 0, 0x00ff_0000]);
    }

    #[test]
    fn the_status_reads_without_a_device() {
        let s = status(true);
        assert_eq!(s.clock.len(), 5);
    }
}
