//! Open apps. Each is a process group: at most one in front, the rest
//! paused with SIGSTOP. A paused app keeps its last frame here, so the panel
//! shows it again before the app runs.

use crate::home::Icon;
use crate::switcher::{self, Card};
use gh0st_core::child;
use gh0st_core::esc::KILL_GRACE_MS;
use gh0st_core::link::{self, Link};
use gh0st_core::usage::AppUsage;
use gh0st_ui::Canvas;

/// How often to look for a leftover group member once the leader has gone,
/// where the shell can't be the subreaper. On Linux it is: the last member
/// of a group is always our child by the time it exits, so its SIGCHLD
/// wakes the sweep and nothing polls.
pub const GROUP_RECHECK_MS: u64 = 200;
const RECHECK: bool = !cfg!(target_os = "linux");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Front,
    Paused,
    /// Left running, as Settings > Apps allows.
    Background,
    /// Sent SIGTERM at this time; SIGKILL follows after the grace.
    Closing {
        since: u64,
        killed: bool,
    },
}

pub struct Task {
    /// The app's `.desktop` file name.
    pub id: String,
    pub name: String,
    pub icon: Icon,
    pub pgid: i32,
    /// Its own cgroup, frozen while it is paused. None on a host.
    pub cgroup: Option<std::path::PathBuf>,
    pub state: State,
    pub leader_done: bool,
    /// What the panel showed when it was paused. About 106 KB.
    pub pixels: Option<Canvas>,
    /// When it was last in front, for the switcher's starting card.
    pub used: u64,
    /// Memory for the switcher, read once per pause: a stopped app's
    /// figure hardly moves. Re-read each sample while it runs behind.
    pub mem_kb: Option<u64>,
    /// The shell's end of the app's link.
    pub link: Option<Link>,
    /// The app answered `hello`: it speaks the link.
    pub linked: bool,
    /// The link version its `hello` gave, no newer than its SDK speaks.
    /// Version 2 takes files.
    pub link_v: u32,
    /// The SDK major it was built on: its `hello`'s word, else
    /// `X-Gh0st-SDK`. None for an app on the raw contract.
    pub sdk: Option<u32>,
    /// `X-Gh0st-Background` in its `.desktop` file.
    pub background: bool,
    /// Running behind and told to `pause`: it draws nothing and reads no
    /// keys, so the shell needs neither its pixels nor a guard.
    pub quiet: bool,
    /// Sent `pause`, answered or not: it is owed a `resume`. One that
    /// answers late pauses all the same, and one stopped first reads the
    /// word once it runs again.
    pub told_pause: bool,
    /// Sent `awake 1`: the screen stays on while it is in front.
    pub awake: bool,
    /// `gh0st session` holds an inhibitor for it: as `awake`, kept apart
    /// so a session that restarts lets go of its own only.
    pub inhibited: bool,
    /// Holds the keyboard itself or can't be paused: the shell can't see
    /// its keys or stop its drawing, so the screen stays on until it
    /// leaves the front.
    pub keeps_on: bool,
    /// Paused with `gh0st audio park` sent: its sound waits on a null sink.
    pub sound_parked: bool,
    /// Started in its sandbox, at this time: one that fails at once may
    /// need more than the sandbox gives.
    pub sandboxed: bool,
    pub started: u64,
    /// One of ours: its `inuse` holds the lock off.
    pub ours: bool,
    /// It said `inuse 1`: the user is at it away from the panel, the
    /// Desktop's TV.
    pub in_use: bool,
    /// The top bar the app asked the shell to draw (link `bar`), while its
    /// page shows one.
    pub bar: Option<gh0st_core::link::Bar>,
    /// It said `mouse 1`: its own session reads the mice (the Desktop's
    /// sway), so the shell reads none.
    pub takes_mouse: bool,
    /// Where its keys hold the cursor (link `cursor`), while they do.
    pub steers: Option<(i32, i32)>,
    /// It said `media 1`: Fn+Q, W and E are its own while it is in front
    /// (the Keyboard's, for the computer it types into).
    pub takes_media_keys: bool,
    /// It answered `hello` with `keys`: it reads no keyboard, and the shell
    /// types into it over the link.
    pub takes_keys: bool,
    /// Its own keyboard (uinput), the only input device its sandbox shows:
    /// the shell types into it while the app is in front.
    pub keyboard: Option<std::os::fd::OwnedFd>,
}

impl Task {
    /// What the shell speaks to it, by its SDK major. A major newer than
    /// this shell's, said only in its `hello` once it runs, gets the
    /// newest the shell knows.
    pub fn speaks(&self) -> link::Speak {
        link::for_sdk(self.sdk).unwrap_or(link::NEWEST)
    }

    /// Lets its cgroup run again, if paused in it.
    pub fn thaw(&self) {
        if let Some(cg) = &self.cgroup {
            child::freeze(cg, false);
        }
    }

    /// The shell types into it, so it reads no device keyboard: the shell
    /// holds that while it is in front.
    pub fn typed_into(&self) -> bool {
        self.takes_keys || self.keyboard.is_some()
    }

    /// Types a key into it, over the link or into its own keyboard.
    pub fn type_key(&self, code: u16, value: i32) {
        if self.takes_keys {
            if let Some(l) = &self.link {
                let m = gh0st_core::link::key_message(code, value);
                l.send(&m.iter().map(String::as_str).collect::<Vec<_>>());
            }
        } else if let Some(k) = &self.keyboard {
            use std::os::fd::AsRawFd;
            gh0st_core::uinput::send_key(k.as_raw_fd(), code, value);
        }
    }

    /// Can come to the front: paused or running behind.
    pub fn resumable(&self) -> bool {
        matches!(self.state, State::Paused | State::Background)
    }

    /// True when the foreground app just lost its session hold. Give it
    /// the full idle timeout, as for an app that sent `awake 0` itself.
    pub fn set_inhibited(&mut self, on: bool) -> bool {
        let released = self.inhibited && !on && self.state == State::Front;
        self.inhibited = on;
        released
    }

    /// Tells an app on the link to pause, and waits up to `wait_ms` for
    /// its answer: quiet if it came.
    pub fn ask_pause(&mut self, wait_ms: u64) {
        let link = self.link.as_ref().filter(|_| self.linked);
        self.told_pause = link.is_some_and(|l| l.send(&["pause"]));
        self.quiet = self.told_pause && link.is_some_and(|l| l.wait_for("paused", wait_ms));
    }

    /// Undoes a `pause`. A quiet app redraws all of itself when told.
    pub fn tell_resume(&mut self) {
        self.quiet = false;
        if std::mem::take(&mut self.told_pause)
            && let Some(l) = &self.link
        {
            l.send(&["resume"]);
        }
    }
}

#[derive(Default)]
pub struct Tasks {
    /// In launch order: the dock and the switcher show this order.
    list: Vec<Task>,
}

impl Tasks {
    pub fn add(&mut self, t: Task) {
        self.list.push(t);
    }

    pub fn iter(&self) -> impl Iterator<Item = &Task> {
        self.list.iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Task> {
        self.list.iter_mut()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Task> {
        self.list.iter_mut().find(|t| t.id == id)
    }

    pub fn get(&self, id: &str) -> Option<&Task> {
        self.list.iter().find(|t| t.id == id)
    }

    pub fn front(&self) -> Option<&Task> {
        self.list.iter().find(|t| t.state == State::Front)
    }

    pub fn front_mut(&mut self) -> Option<&mut Task> {
        self.list.iter_mut().find(|t| t.state == State::Front)
    }

    pub fn any_paused(&self) -> bool {
        self.list.iter().any(|t| t.state != State::Front)
    }

    /// The background app used last: the one a stray pixel most likely
    /// came from.
    /// The newest app running behind that may draw over the shell: one
    /// told to pause on the link draws nothing.
    pub fn background_mut(&mut self) -> Option<&mut Task> {
        self.list
            .iter_mut()
            .filter(|t| t.state == State::Background && !t.quiet)
            .max_by_key(|t| t.used)
    }

    /// The reaper saw `pid` exit.
    pub fn exited(&mut self, pid: i32) {
        if let Some(t) = self.list.iter_mut().find(|t| t.pgid == pid) {
            t.leader_done = true;
        }
    }

    /// Asks an app to exit. Asking again doesn't move its kill later.
    pub fn close(&mut self, id: &str, now: u64) {
        if let Some(t) = self.get_mut(id) {
            if matches!(t.state, State::Closing { .. }) {
                return;
            }
            // A frozen app hears nothing until it thaws.
            t.thaw();
            child::terminate(t.pgid);
            t.state = State::Closing {
                since: now,
                killed: false,
            };
            t.pixels = None;
        }
    }

    /// Asks every app to exit, for a shell that is stopping.
    pub fn close_all(&mut self, now: u64) {
        let ids: Vec<String> = self.list.iter().map(|t| t.id.clone()).collect();
        for id in ids {
            self.close(&id, now);
        }
    }

    /// Kills apps past their grace and drops the ones whose group is gone.
    /// Returns the dropped ones.
    pub fn sweep(&mut self, now: u64) -> Vec<Task> {
        for t in &mut self.list {
            // The leader of a paused app died; what is left is stopped and
            // would never exit on its own.
            if t.leader_done && t.state == State::Paused && child::group_alive(t.pgid) {
                t.thaw();
                child::terminate(t.pgid);
                t.state = State::Closing {
                    since: now,
                    killed: false,
                };
                t.pixels = None;
            }
            if let State::Closing { since, killed } = &mut t.state
                && !*killed
                && now >= *since + KILL_GRACE_MS
            {
                child::kill(t.pgid);
                *killed = true;
            }
        }
        let (gone, kept): (Vec<Task>, Vec<Task>) = std::mem::take(&mut self.list)
            .into_iter()
            .partition(|t| t.leader_done && !child::group_alive(t.pgid));
        self.list = kept;
        gone
    }

    /// When `sweep` next has work that no signal will announce.
    pub fn next_at(&self, now: u64) -> Option<u64> {
        let recheck =
            (RECHECK && self.list.iter().any(|t| t.leader_done)).then_some(now + GROUP_RECHECK_MS);
        let kill = self.list.iter().find_map(|t| match t.state {
            State::Closing {
                since,
                killed: false,
            } => Some(since + KILL_GRACE_MS),
            _ => None,
        });
        gh0st_core::rt::earliest([recheck, kill])
    }

    /// What the switcher shows per app: memory as last read, with CPU from
    /// `cpu_of` for an app running behind.
    pub fn usage(&self, cpu_of: impl Fn(&str) -> Option<f32>) -> Vec<(&str, AppUsage)> {
        self.list
            .iter()
            .filter_map(|t| {
                // Zero means no member could be read (run through sudo):
                // no figure beats a wrong one.
                let mem_kb = t.mem_kb.filter(|&m| m > 0)?;
                let cpu = cpu_of(&t.id);
                Some((t.id.as_str(), AppUsage { mem_kb, cpu }))
            })
            .collect()
    }

    /// The switcher's cards, in the same order.
    pub fn cards(&self) -> Vec<Card> {
        self.list
            .iter()
            // A chooser belongs to the app it serves: no card of its own.
            .filter(|t| !t.id.starts_with("gh0st-picker-"))
            .map(|t| Card {
                id: t.id.clone(),
                name: t.name.clone(),
                icon: t.icon.clone(),
                state: match t.state {
                    State::Closing { .. } => switcher::State::Closing,
                    State::Background => switcher::State::Running,
                    _ => switcher::State::Paused,
                },
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, pgid: i32, used: u64) -> Task {
        Task {
            id: id.into(),
            name: id.into(),
            icon: Icon::Letter { tint: 0 },
            pgid,
            cgroup: None,
            state: State::Paused,
            leader_done: false,
            pixels: None,
            used,
            mem_kb: None,
            link: None,
            linked: false,
            link_v: 0,
            sdk: None,
            background: false,
            quiet: false,
            told_pause: false,
            awake: false,
            inhibited: false,
            keeps_on: false,
            sound_parked: false,
            sandboxed: false,
            started: 0,
            ours: false,
            in_use: false,
            bar: None,
            takes_mouse: false,
            steers: None,
            takes_media_keys: false,
            takes_keys: false,
            keyboard: None,
        }
    }

    #[test]
    fn only_a_foreground_release_restarts_the_idle_timer() {
        let mut t = task("a", 999_991, 0);
        t.state = State::Front;
        assert!(!t.set_inhibited(false));
        assert!(!t.set_inhibited(true));
        assert!(!t.set_inhibited(true));
        assert!(t.set_inhibited(false));
        assert!(!t.set_inhibited(false));
        for state in [State::Paused, State::Background] {
            t.state = State::Front;
            t.awake = true;
            assert!(!t.set_inhibited(true));
            t.state = state;
            assert!(!t.set_inhibited(false));
            assert!(!t.inhibited && t.awake);
        }
    }

    #[test]
    fn a_task_goes_once_its_leader_is_reaped_and_its_group_is_empty() {
        let mut t = Tasks::default();
        // No process has these ids, so their groups count as gone.
        t.add(task("a", 999_991, 5));
        t.add(task("b", 999_992, 9));
        assert!(t.sweep(0).is_empty(), "leaders still running");
        t.exited(999_991);
        let recheck = RECHECK.then_some(100 + GROUP_RECHECK_MS);
        assert_eq!(t.next_at(100), recheck, "Linux waits for SIGCHLD");
        let gone = t.sweep(0);
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].id, "a");
        assert_eq!(t.cards().len(), 1);
    }

    #[test]
    fn closing_kills_after_the_grace() {
        let mut t = Tasks::default();
        t.add(task("a", 999_993, 0));
        t.close("a", 1000);
        assert_eq!(t.next_at(1000), Some(1000 + KILL_GRACE_MS));
        assert_eq!(t.cards()[0].state, switcher::State::Closing);
        t.sweep(1000 + KILL_GRACE_MS);
        assert_eq!(
            t.get("a").unwrap().state,
            State::Closing {
                since: 1000,
                killed: true
            }
        );
        assert_eq!(t.next_at(5000), None);
    }

    #[test]
    fn closing_again_keeps_the_kill_time() {
        let mut t = Tasks::default();
        t.add(task("a", 999_994, 0));
        t.close("a", 1000);
        t.close("a", 2000);
        t.close_all(2500);
        assert_eq!(t.next_at(2500), Some(1000 + KILL_GRACE_MS));
    }

    #[test]
    fn a_linked_app_is_asked_to_pause_and_answers() {
        let (shell, theirs) = Link::pair().unwrap();
        let app = Link::from_fd(theirs).unwrap();
        let answer = std::thread::spawn(move || {
            assert!(app.wait_for("pause", 1000));
            app.send(&["paused"]);
            app
        });
        let mut t = task("a", 999_995, 0);
        t.link = Some(shell);
        t.linked = true;
        t.ask_pause(1000);
        assert!(t.quiet && t.told_pause);
        let app = answer.join().unwrap();
        t.tell_resume();
        assert!(app.recv().is_some_and(|m| m == ["resume"]));
        assert!(!t.quiet && !t.told_pause);
        // Off the link: not asked.
        t.linked = false;
        t.ask_pause(10);
        assert!(!t.quiet && !t.told_pause);
        assert!(app.recv().is_none(), "not asked");
    }

    #[test]
    fn an_app_that_answers_late_is_still_told_to_resume() {
        let (shell, theirs) = Link::pair().unwrap();
        let app = Link::from_fd(theirs).unwrap();
        let mut t = task("a", 999_996, 0);
        t.link = Some(shell);
        t.linked = true;
        // No answer in time: not quiet, but it will pause once it reads
        // the word, so it is owed a resume.
        t.ask_pause(10);
        assert!(!t.quiet && t.told_pause);
        assert!(app.recv().is_some_and(|m| m == ["pause"]));
        app.send(&["paused"]);
        t.tell_resume();
        assert!(app.recv().is_some_and(|m| m == ["resume"]));
        t.tell_resume();
        assert!(app.recv().is_none(), "once");
    }
}
