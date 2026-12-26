//! The device's keyboard is missing: its driver found the I2C bus held as it
//! probed, and the kernel never tries again (docs/hardware-facts.md). The
//! shell can't run without it, so it says so on the panel in place of the
//! boot splash, and starts if the keyboard does come.

use gh0st_core::input_dir::{INPUT_DIR, InputDir};
use gh0st_core::{evdev, rt};
use gh0st_ui::Canvas;
use gh0st_ui::theme::{Theme, Tone};
use gh0st_ui::widgets;
use std::path::Path;

/// udev can still be loading the driver as the shell starts, and the driver
/// tries for 2 s.
const GRACE_MS: u64 = 5000;
/// Between looks when there is no `/dev/input` to watch.
const LOOK_MS: u64 = 1000;

#[derive(Debug, PartialEq, Eq)]
pub enum End {
    Found,
    /// systemd stops the shell.
    Stopped,
}

pub fn draw(c: &mut Canvas, t: &Theme) {
    let screen = c.bounds();
    c.clear(screen, t.c.bg);
    let m = widgets::Message {
        icon: "keyboard",
        tone: Some(Tone::Critical),
        text: "Keyboard not found",
        note: "Unplug anything on the Grove port.\nThen turn the side switch off and on.",
        keys: &[],
    };
    widgets::message(c, t, screen, &m);
}

/// Returns once the keyboard can be opened. `show` puts [`draw`] on the
/// panel, once, when it is late.
pub fn wait(show: impl FnOnce()) -> std::io::Result<End> {
    let signals = rt::Signals::install(&[libc::SIGTERM, libc::SIGINT])?;
    let ready = || evdev::find().is_some_and(|p| std::fs::File::open(p).is_ok());
    wait_in(Path::new(INPUT_DIR), &signals, GRACE_MS, ready, show)
}

fn wait_in(
    dir: &Path,
    signals: &rt::Signals,
    grace: u64,
    mut ready: impl FnMut() -> bool,
    show: impl FnOnce(),
) -> std::io::Result<End> {
    let (mut nodes, _) = InputDir::open(dir);
    let mut late = Some((rt::now_ms() + grace, show));
    let mut changes = Vec::new();
    loop {
        if ready() {
            return Ok(End::Found);
        }
        let now = rt::now_ms();
        if late.as_ref().is_some_and(|(at, _)| now >= *at)
            && let Some((_, show)) = late.take()
        {
            show();
        }
        let look = nodes.fd().is_none().then_some(now + LOOK_MS);
        let mut fds = vec![rt::pollfd(signals.fd())];
        fds.extend(nodes.fd().map(rt::pollfd));
        rt::wait(
            &mut fds,
            rt::earliest([look, late.as_ref().map(|(at, _)| *at)]),
        )?;
        if !signals.drain().is_empty() {
            return Ok(End::Stopped);
        }
        nodes.read(&mut changes);
        changes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    // One test: the signal pipe is the process's.
    #[test]
    fn it_waits_says_so_when_late_and_stops_on_a_signal() {
        let signals = rt::Signals::install(&[libc::SIGUSR2]).unwrap();
        let dir = std::env::temp_dir().join(format!("gh0st-nokb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shown = Cell::new(0);
        let show = || shown.set(shown.get() + 1);

        // There in time: nothing is drawn.
        let end = wait_in(&dir, &signals, 60_000, || true, show).unwrap();
        assert_eq!((end, shown.get()), (End::Found, 0));

        // Late: drawn once, and the node still starts the shell.
        let node = dir.join("event0");
        let made = node.clone();
        let maker = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            std::fs::write(made, b"").unwrap();
        });
        let end = wait_in(&dir, &signals, 100, || node.exists(), show).unwrap();
        maker.join().unwrap();
        assert_eq!((end, shown.get()), (End::Found, 1));

        // Never there: a stop ends the wait.
        // SAFETY: a signal to ourselves, with the handler installed above.
        unsafe { libc::raise(libc::SIGUSR2) };
        let end = wait_in(&dir, &signals, 60_000, || false, show).unwrap();
        assert_eq!((end, shown.get()), (End::Stopped, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
