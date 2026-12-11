//! The Updates app's first page: what the engine found, how far it is,
//! and the one thing Enter does now (check, install, restart, try again).
//! It watches the engine's files with inotify and draws only when they
//! change; the one timer moves a progress segment while it is on screen.

use crate::packages::Packages;
use crate::words;
use gh0st_app::helper::{Finished, Helper};
use gh0st_app::prelude::*;
use gh0st_app::system;
use gh0st_core::i18n::{tr, tr_arg, tr_args};
use gh0st_core::update::{self, Group, MIN_BATTERY, Outcome, Phase, Progress, Restart, State};
use gh0st_ui::Rect;
use gh0st_ui::widgets::{self, Row as WRow, Trailing};

const APP_ICON: &str = "refresh-cw";
/// Dialog ids.
const ASK_PASSWORD: u32 = 900;
const ASK_INSTALL: u32 = 1;
/// Helper calls.
const CHECK: u32 = 1;
const INSTALL: u32 = 2;
const STOP: u32 = 3;
const CLEAN: u32 = 4;
const REBOOT: u32 = 5;
const REMOVE: u32 = 6;
/// Menu commands.
const CMD_INSTALL: u32 = 10;
const CMD_CHECK: u32 = 11;
const CMD_LIST: u32 = 12;
const CMD_CLEAN: u32 = 13;
const CMD_UNUSED: u32 = 14;
const ASK_UNUSED: u32 = 2;
/// A started unit has this long to show progress before the page stops
/// saying "Starting".
const START_MS: u64 = 15_000;
/// A frame of the moving segment.
const SEGMENT_MS: u64 = 60;
const ARCHIVES: &str = "/var/cache/apt/archives";

/// What the page shows.
#[derive(Clone, Debug, PartialEq)]
enum View {
    Never,
    Current,
    Ready,
    /// The kernel set is in the list, the battery under 30% and no charger.
    KernelBattery(u8),
    Busy(Progress),
    Done(Restart),
    Problem(Outcome),
}

pub struct Updates {
    state: State,
    progress: Option<Progress>,
    /// A check or install was asked for and the engine hasn't shown up yet.
    starting: Option<bool>,
    /// The state file's mtime when it was asked: a run that ends before
    /// writing progress (offline, the battery) still rewrites the state.
    starting_from: Option<std::time::SystemTime>,
    /// The last install's restart is still owed. Read in `reload`: it walks
    /// /proc.
    restart_owed: bool,
    start_timer: Option<Timer>,
    helper: Helper,
    battery: Option<system::Battery>,
    /// Bytes of downloaded debs apt keeps.
    cache: u64,
    phase: u8,
    segment: Option<Timer>,
    watch: Option<(gh0st_core::status::Watch, Watch)>,
    /// `systemctl --user` steps of a Gh0st restart.
    shell_jobs: Vec<Job>,
    h24: bool,
}

impl Default for Updates {
    fn default() -> Self {
        Updates::new()
    }
}

impl Updates {
    pub fn new() -> Updates {
        Updates {
            state: State::default(),
            progress: None,
            starting: None,
            starting_from: None,
            restart_owed: false,
            start_timer: None,
            helper: Helper::new(ASK_PASSWORD),
            battery: None,
            cache: 0,
            phase: 0,
            segment: None,
            watch: None,
            shell_jobs: Vec::new(),
            h24: true,
        }
    }

    fn reload(&mut self) {
        self.state = State::load();
        self.progress = Progress::load();
        let rewritten = state_mtime() != self.starting_from;
        if self.progress.is_some() || (rewritten && !update::engine_running()) {
            self.starting = None;
        }
        self.restart_owed = !update::restart_done(&self.state);
        self.battery = system::battery();
        self.cache = cache_bytes();
    }

    fn view(&self) -> View {
        let st = &self.state;
        if let Some(p) = &self.progress {
            return View::Busy(p.clone());
        }
        if let Some(install) = self.starting {
            return View::Busy(Progress {
                install,
                phase: if install {
                    Phase::Download
                } else {
                    Phase::Lists
                },
                percent: None,
                ..Progress::default()
            });
        }
        if st.restart != Restart::None && self.restart_owed {
            return View::Done(st.restart);
        }
        let ready = !st.packages.is_empty();
        match st.outcome {
            Outcome::None if st.checked == 0 => View::Never,
            Outcome::Ok | Outcome::None if ready => match self.kernel_short() {
                Some(pct) => View::KernelBattery(pct),
                None => View::Ready,
            },
            Outcome::Ok | Outcome::None => View::Current,
            Outcome::BatteryKernel => View::KernelBattery(self.battery.map_or(0, |b| b.percent)),
            o => View::Problem(o),
        }
    }

    /// The battery's percent when the kernel set is in the list and the
    /// battery is too low for it.
    fn kernel_short(&self) -> Option<u8> {
        let b = self.battery?;
        (self.state.kernel() && !b.charging && b.percent < MIN_BATTERY).then_some(b.percent)
    }

    fn busy(&self) -> bool {
        matches!(self.view(), View::Busy(_))
    }

    /// Stop works for a check, and for an install until dpkg starts.
    fn stoppable(&self) -> bool {
        match self.view() {
            View::Busy(p) => !p.install || matches!(p.phase, Phase::Lists | Phase::Download),
            _ => false,
        }
    }

    fn check(&mut self, cx: &mut Cx) {
        if !self.helper.busy(CHECK) && !self.busy() {
            self.helper.run(cx, CHECK, &["update-check"]);
        }
    }

    /// Enter on the ready list: the battery first, then a card to confirm,
    /// then the password.
    fn ask_install(&mut self, cx: &mut Cx) {
        self.battery = system::battery();
        if let Some(pct) = self.kernel_short() {
            cx.toast_tone(
                Tone::Warning,
                &gh0st_core::i18n::tr_args(
                    "Kernel update needs {required}%, at {current}%",
                    &[
                        ("{required}", &MIN_BATTERY.to_string()),
                        ("{current}", &pct.to_string()),
                    ],
                ),
            );
            return;
        }
        let st = &self.state;
        let title = tr_arg(
            "Install {updates}?",
            "{updates}",
            words::updates(st.packages.len()),
        );
        let mut line = tr_arg(
            "{size} to download.",
            "{size}",
            update::size_text(st.download()),
        );
        match st.needs() {
            Restart::Device => line.push_str(tr(" The device restarts at the end.")),
            Restart::Shell => line.push_str(tr(" Gh0st restarts at the end.")),
            Restart::None => {}
        }
        cx.ask(ASK_INSTALL, Dialog::confirm(&title, &line).yes("install"));
    }

    /// The menu's Remove unused: a card that names them, then the password.
    fn ask_unused(&mut self, cx: &mut Cx) {
        let u = &self.state.unused;
        if u.is_empty() || self.busy() {
            return;
        }
        let title = tr_arg("Remove {packages}?", "{packages}", words::unused(u.len()));
        let names = words::names(&u.iter().map(|p| p.name.as_str()).collect::<Vec<_>>());
        let size = update::size_text(self.state.frees());
        let line = tr_args(
            "{names}. Nothing needs them now. Frees {size}.",
            &[("{names}", &names), ("{size}", &size)],
        );
        cx.ask(ASK_UNUSED, Dialog::confirm(&title, &line).yes("remove"));
    }

    fn restart(&mut self, cx: &mut Cx, r: Restart) {
        match r {
            Restart::Device => self.helper.run(cx, REBOOT, &["power", "reboot"]),
            Restart::Shell => {
                // The shell is a user unit; restarting it closes this app.
                self.shell_jobs
                    .push(cx.spawn(&["systemctl", "--user", "daemon-reload"]));
            }
            Restart::None => {}
        }
    }

    fn enter(&mut self, cx: &mut Cx) {
        match self.view() {
            View::Never | View::Current => self.check(cx),
            View::Ready => self.ask_install(cx),
            View::Done(r) => self.restart(cx, r),
            View::Problem(o) => {
                // An install that couldn't run tries again as an install.
                let install_problem = matches!(
                    o,
                    Outcome::Battery | Outcome::Space | Outcome::Locked | Outcome::Stopped
                );
                if install_problem && !self.state.packages.is_empty() {
                    self.ask_install(cx);
                } else {
                    self.check(cx);
                }
            }
            // The charger may be in by now: the battery is read again.
            View::KernelBattery(_) => self.ask_install(cx),
            View::Busy(_) => {}
        }
    }

    fn finished(&mut self, cx: &mut Cx, f: Finished) {
        match (f.tag, f.result) {
            (CHECK | INSTALL | REMOVE, Ok(_)) => {
                self.starting = Some(f.tag == INSTALL);
                self.starting_from = state_mtime();
                if let Some(t) = self.start_timer.take() {
                    cx.cancel(t);
                }
                self.start_timer = Some(cx.after(START_MS));
            }
            (STOP, Ok(_)) => cx.toast("Stopping\u{2026}"),
            (CLEAN, Ok(_)) => {
                self.cache = cache_bytes();
                cx.toast_tone(Tone::Ok, "Downloads cleared");
            }
            (_, Ok(_)) => {}
            (_, Err(why)) => {
                if why != "Cancelled" {
                    cx.toast_tone(Tone::Critical, &why);
                }
            }
        }
        self.sync_segment(cx);
    }

    /// The moving segment runs only while a bar has no percent and the
    /// page is in front.
    fn sync_segment(&mut self, cx: &mut Cx) {
        let want = cx.in_front() && matches!(self.view(), View::Busy(p) if p.percent.is_none());
        match (want, self.segment) {
            (true, None) => self.segment = Some(cx.every(SEGMENT_MS)),
            (false, Some(t)) => {
                cx.cancel(t);
                self.segment = None;
            }
            _ => {}
        }
    }

    fn draw_ready(&self, ui: &mut Ui) {
        column(ui, |ui| self.ready_column(ui));
    }

    fn ready_column(&self, ui: &mut Ui) {
        let st = &self.state;
        let t = *ui.theme();
        let title = format!(
            "{} · {}",
            words::updates(st.packages.len()),
            update::size_text(st.download())
        );
        let keys = [KeyHint::new("Enter", "install").runs(CMD_INSTALL)];
        ui.header(&Header::new(tr(&title)).keys(&keys));
        let groups: Vec<(Group, Vec<&update::Package>)> =
            [Group::Gh0st, Group::Security, Group::System]
                .into_iter()
                .map(|g| (g, st.packages.iter().filter(|p| p.group == g).collect()))
                .filter(|(_, mine): &(Group, Vec<_>)| !mine.is_empty())
                .collect();
        // Lines under the groups: what waits, and what goes.
        let mut notes = Vec::new();
        if st.held > 0 {
            notes.push(gh0st_core::i18n::tr_arg(
                "{count} more wait for the rest of their set",
                "{count}",
                st.held,
            ));
        }
        if let Some(note) = words::skipped(st) {
            notes.push(note);
        }
        let notes_h = notes.len() as i32 * t.m.line_h;
        // Every group shows: with no room for their notes, one line each.
        // A summary, not a list: Enter installs them all, so no row is
        // selected.
        let full = groups.len() as i32 * t.m.app_row_h <= ui.rest().h - notes_h;
        let row_h = if full { t.m.app_row_h } else { t.m.row_h };
        for (g, mine) in groups {
            let count = mine.len().to_string();
            let tone = if g == Group::Security {
                Tone::Ok
            } else {
                Tone::Info
            };
            let tint = if g == Group::Security {
                t.c.ok
            } else {
                t.c.accent
            };
            let row = WRow {
                icon: Some(words::group_icon(g)),
                tint,
                label: words::group_name(g),
                trailing: Trailing::Tag(&count, tone),
            };
            let r = ui.take(row_h);
            if full {
                widgets::note_row(
                    ui.canvas(),
                    &t,
                    r,
                    &row,
                    &words::group_note(&mine),
                    false,
                    None,
                );
            } else {
                widgets::list_row(ui.canvas(), &t, r, &row, false, None);
            }
        }
        let rest = ui.rest();
        if rest.h >= notes_h {
            for (i, note) in notes.iter().enumerate() {
                let y = rest.bottom() - notes_h + i as i32 * t.m.line_h;
                let r = Rect::new(rest.x, y, rest.w, t.m.line_h);
                widgets::text_in(ui.canvas(), t.f.small, r, note, t.c.muted);
            }
        }
    }

    fn draw_busy(&self, ui: &mut Ui, p: &Progress) {
        let n = self.state.packages.len();
        let title = match (p.install, p.phase) {
            (true, _) if p.item == update::UNUSED_ITEM => "Removing unused packages".to_string(),
            (false, _) => "Checking for updates".to_string(),
            (true, Phase::Lists) => "Checking before installing".to_string(),
            (true, Phase::Download) => tr_arg(
                "Downloading {updates}",
                "{updates}",
                words::updates(n.max(p.m as usize)),
            ),
            (true, Phase::Install) => tr_arg(
                "Installing {updates}",
                "{updates}",
                words::updates(n.max(p.m as usize)),
            ),
            (true, Phase::Clean) => "Cleaning up".to_string(),
        };
        let label = match p.phase {
            _ if self.progress.is_none() => "Starting\u{2026}".to_string(),
            Phase::Lists if p.m > 0 => tr_args(
                "Package lists · {done} of {total}",
                &[("{done}", &p.n.to_string()), ("{total}", &p.m.to_string())],
            ),
            Phase::Lists => "Package lists".to_string(),
            Phase::Download if p.total > 0 => tr_args(
                "{done} of {total}",
                &[
                    ("{done}", &update::size_text(p.done)),
                    ("{total}", &update::size_text(p.total)),
                ],
            ),
            Phase::Download => "Downloading".to_string(),
            Phase::Install if !p.item.is_empty() => tr_args(
                "{package} · {done} of {total}",
                &[
                    ("{package}", &p.item),
                    ("{done}", &(p.n + 1).min(p.m.max(1)).to_string()),
                    ("{total}", &p.m.to_string()),
                ],
            ),
            Phase::Install => "Installing".to_string(),
            Phase::Clean => "Clearing the download cache".to_string(),
        };
        let note = if self.stoppable() {
            "You can leave. It carries on."
        } else {
            "Keep it on until it is done."
        };
        let steps = p.install || self.starting == Some(true);
        column(ui, |ui| {
            ui.header(&Header::new(tr(&title)));
            ui.progress(&label, p.percent, self.phase);
            ui.note(tr(note));
            if steps {
                let step = match p.phase {
                    Phase::Lists | Phase::Download => 1,
                    Phase::Install | Phase::Clean => 2,
                };
                // At the foot, where it stays as the lines above change.
                let t = *ui.theme();
                ui.space(ui.rest().h - t.m.stepper_h - t.m.margin_v);
                let r = ui.take(t.m.stepper_h);
                let names = ["Check", "Download", "Install", "Restart"];
                widgets::stepper(ui.canvas(), &t, r, &names, step);
            }
        });
    }

    fn draw_problem(&self, ui: &mut Ui, o: Outcome) {
        let why = update::failure_message(o, &self.state.why);
        let retry = [("Enter", "try again")];
        let (icon, tone, text, note): (&str, Tone, &str, String) = match o {
            Outcome::Offline => (
                "wifi-off",
                Tone::Critical,
                "No network",
                "Join Wi-Fi in Settings, then try again.".into(),
            ),
            Outcome::Metered => (
                "wifi",
                Tone::Warning,
                "Waiting for Wi-Fi",
                "The daily check skips metered networks.".into(),
            ),
            Outcome::Clock => (
                "clock",
                Tone::Warning,
                "The clock is behind",
                "Set the date in Settings > System, then try again.".into(),
            ),
            Outcome::Space => (
                "hard-drive",
                Tone::Warning,
                "Not enough space",
                tr_arg(
                    "{reason}\nClear downloads from the menu (8).",
                    "{reason}",
                    &why,
                ),
            ),
            Outcome::Battery => ("battery-full", Tone::Warning, "Battery low", why),
            Outcome::Locked => (
                "triangle-alert",
                Tone::Warning,
                "Another install is running",
                "The Store may be installing. Try again soon.".into(),
            ),
            Outcome::Stopped => ("square", Tone::Info, "Stopped", "Nothing changed.".into()),
            _ => ("circle-x", Tone::Critical, "Update failed", why),
        };
        ui.notice(icon, Some(tone), text, tr(&note), &retry);
    }
}

/// What a chip does. The chips and the keys come from one list, so a key
/// runs only what its chip shows.
#[derive(Clone, Copy)]
enum ChipDo {
    Stop,
    Check,
    List,
}

impl Updates {
    /// One chip on 6, a pair on 5 and 7. Where Enter checks, no chip does.
    fn chips(&self) -> Vec<(u8, Chip, ChipDo)> {
        let check = || (5, Chip::new("refresh-cw", "Check"), ChipDo::Check);
        let list = || (7, Chip::new("list", "List"), ChipDo::List);
        match self.view() {
            View::Busy(_) if self.stoppable() => {
                vec![(6, Chip::new("square", "Stop").danger(), ChipDo::Stop)]
            }
            View::Ready | View::KernelBattery(_) => vec![check(), list()],
            View::Problem(_) if !self.state.packages.is_empty() => vec![check(), list()],
            _ => vec![],
        }
    }
}

impl Page for Updates {
    fn title(&self) -> &str {
        gh0st_core::i18n::tr("Updates")
    }

    fn icon(&self) -> &str {
        APP_ICON
    }

    fn status(&self) -> Option<(&str, Tone)> {
        (self.state.channel == "edge").then(|| (gh0st_core::i18n::tr("EDGE"), Tone::Warning))
    }

    fn start(&mut self, cx: &mut Cx) {
        self.h24 = cx.settings().config().clock_24h();
        self.reload();
        if let Some(w) = watch_dirs() {
            let id = cx.watch(w.fd());
            self.watch = Some((w, id));
        }
        self.sync_segment(cx);
    }

    fn stop(&mut self, cx: &mut Cx) {
        if let Some((_, id)) = self.watch.take() {
            cx.unwatch(id);
        }
    }

    fn uncovered(&mut self, cx: &mut Cx) {
        self.reload();
        self.sync_segment(cx);
    }

    fn front(&mut self, _: bool, cx: &mut Cx) {
        self.sync_segment(cx);
    }

    fn ready(&mut self, _: Watch, cx: &mut Cx) {
        if let Some((w, _)) = &self.watch {
            w.drain();
        }
        let before = self.view();
        self.reload();
        if self.view() != before || matches!(before, View::Busy(_)) {
            cx.redraw();
        }
        self.sync_segment(cx);
    }

    fn timer(&mut self, timer: Timer, cx: &mut Cx) {
        if Some(timer) == self.segment {
            self.phase = self.phase.wrapping_add(8);
            return;
        }
        if Some(timer) == self.start_timer {
            self.start_timer = None;
            self.starting = None;
            self.reload();
            self.sync_segment(cx);
        }
    }

    fn job(&mut self, job: Job, event: JobEvent, cx: &mut Cx) {
        if let Some(i) = self.shell_jobs.iter().position(|j| *j == job) {
            if let JobEvent::Done(code) = event {
                self.shell_jobs.remove(i);
                if code == Some(0) && self.shell_jobs.is_empty() {
                    self.shell_jobs.push(cx.spawn(&[
                        "systemctl",
                        "--user",
                        "restart",
                        "gh0st.service",
                    ]));
                } else if code != Some(0) {
                    cx.toast_tone(Tone::Critical, "Couldn't restart Gh0st");
                }
            }
            return;
        }
        if let Some(f) = self.helper.job(cx, job, event) {
            self.finished(cx, f);
        }
    }

    fn answer(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        if id == ASK_INSTALL {
            if answer != Answer::No {
                self.helper.run(cx, INSTALL, &["update-install"]);
            }
            return;
        }
        if id == ASK_UNUSED {
            if answer != Answer::No {
                self.helper.run(cx, REMOVE, &["update-autoremove"]);
            }
            return;
        }
        if let Some(f) = self.helper.answer(cx, id, answer) {
            self.finished(cx, f);
        }
    }

    fn bars(&self) -> Bars {
        self.chips()
            .into_iter()
            .fold(Bars::top(), |b, (n, chip, _)| b.chip(n, chip))
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        let chip = match key {
            Key::Soft(n) => self.chips().into_iter().find(|c| c.0 == n).map(|c| c.2),
            _ => None,
        };
        match (key, chip) {
            (Key::Enter, _) => self.enter(cx),
            (_, Some(ChipDo::Stop)) => self.helper.run(cx, STOP, &["update-stop"]),
            (_, Some(ChipDo::Check)) => self.check(cx),
            (_, Some(ChipDo::List)) => {
                cx.push(Packages::new(&self.state.packages, &self.state.unused))
            }
            _ => {}
        }
        self.sync_segment(cx);
    }

    fn commands(&self, c: &mut Commands) {
        let busy = self.busy();
        let ready = matches!(self.view(), View::Ready);
        let has = !self.state.packages.is_empty();
        c.group("Updates");
        c.add(Command::action(CMD_INSTALL, "Install all").enabled(ready));
        c.add(Command::action(CMD_CHECK, "Check now").enabled(!busy));
        c.add(
            Command::action(CMD_LIST, "List packages")
                .opens()
                .enabled(has || !self.state.unused.is_empty()),
        );
        let unused = if self.state.unused.is_empty() {
            gh0st_core::i18n::tr("Remove unused").into()
        } else {
            tr_arg(
                "Remove unused, {size}",
                "{size}",
                update::size_text(self.state.frees()),
            )
        };
        c.add(Command::action(CMD_UNUSED, unused).enabled(!busy && !self.state.unused.is_empty()));
        let clean = if self.cache > 0 {
            tr_arg(
                "Clear downloads, {size}",
                "{size}",
                update::size_text(self.cache),
            )
        } else {
            gh0st_core::i18n::tr("Clear downloads").into()
        };
        c.add(Command::action(CMD_CLEAN, clean).enabled(!busy && self.cache > 0));
    }

    fn command(&mut self, id: u32, _: Step, cx: &mut Cx) {
        match id {
            CMD_INSTALL => self.ask_install(cx),
            CMD_CHECK => self.check(cx),
            CMD_LIST => cx.push(Packages::new(&self.state.packages, &self.state.unused)),
            CMD_CLEAN => self.helper.run(cx, CLEAN, &["apt-clean"]),
            CMD_UNUSED => self.ask_unused(cx),
            _ => {}
        }
    }

    fn draw(&self, ui: &mut Ui) {
        let st = &self.state;
        let now = gh0st_core::notify::now_secs();
        let channel = words::channel_name(&st.channel);
        match self.view() {
            View::Never => ui.notice(
                APP_ICON,
                None,
                "Not checked yet",
                &gh0st_core::i18n::tr_arg("{channel} channel", "{channel}", gh0st_core::i18n::tr(channel)),
                &[("Enter", "check now")],
            ),
            View::Current => {
                let note = words::current_note(st, system::version(), now, self.h24);
                ui.notice(
                    "circle-check",
                    Some(Tone::Ok),
                    "Up to date",
                    &note,
                    &[("Enter", "check now")],
                );
            }
            View::Ready => self.draw_ready(ui),
            View::KernelBattery(pct) => ui.notice(
                "triangle-alert",
                Some(Tone::Warning),
                &gh0st_core::i18n::tr_arg("Kernel update needs {required}%", "{required}", MIN_BATTERY),
                &gh0st_core::i18n::tr_arg("The battery is at {current}%. Plug in the charger, then install.\nA power cut here can stop the device booting.", "{current}", pct),
                &[("Enter", "install")],
            ),
            View::Busy(p) => self.draw_busy(ui, &p),
            View::Done(r) => {
                let text = match st.installed_count {
                    0 | 1 => "Update installed".to_string(),
                    n => tr_arg("{count} updates installed", "{count}", n),
                };
                let (note, key) = match r {
                    Restart::Device => ("Restart to start the new system", "restart"),
                    _ => (
                        "Restarting Gh0st OS closes open apps\nand locks the screen",
                        "restart Gh0st",
                    ),
                };
                ui.notice(
                    "circle-check",
                    Some(Tone::Ok),
                    &text,
                    note,
                    &[("Enter", key)],
                );
            }
            View::Problem(o) => self.draw_problem(ui, o),
        }
    }
}

/// The page a margin in from each side: the rows fill it and the text
/// lines up with a plain row's label.
fn column(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    let a = ui.area();
    let m = ui.theme().m;
    ui.region(Rect::new(a.x + m.margin, a.y, a.w - 2 * m.margin, a.h), f);
}

fn state_mtime() -> Option<std::time::SystemTime> {
    std::fs::metadata(State::path())
        .and_then(|m| m.modified())
        .ok()
}

/// Bytes of the debs apt keeps after a download.
fn cache_bytes() -> u64 {
    std::fs::read_dir(ARCHIVES)
        .map(|d| {
            d.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "deb"))
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

#[cfg(target_os = "linux")]
fn watch_dirs() -> Option<gh0st_core::status::Watch> {
    let (state, run) = (update::state_dir(), update::run_dir());
    gh0st_core::status::Watch::dirs(&[state.as_path(), run.as_path()]).ok()
}

#[cfg(not(target_os = "linux"))]
fn watch_dirs() -> Option<gh0st_core::status::Watch> {
    None
}
