// Release builds abort on a panic, and here a panic takes the screen with it.
#![cfg_attr(not(test), deny(clippy::unwrap_used))]
#![doc = include_str!("../../../docs/sdk.md")]

mod bars;
mod clipboard;
mod command;
mod dialog;
mod field;
mod form;
pub mod frames;
pub mod gfx;
pub mod helper;
mod hit;
mod key;
mod list;
pub mod media;
mod menu;
mod nettool;
mod page;
pub mod portal;
mod run;
mod runtime;
mod search;
pub mod secret;
pub mod sidecar;
mod slider;
mod steps;
pub mod system;
pub mod testing;
mod tiles;
mod ui;
pub mod watch;

pub use bars::{Bars, Chip};
pub use command::{Command, Commands, Hit, Step};
pub use dialog::{Answer, Dialog};
pub use field::{Edit, TextField};
pub use form::Form;
/// Where a raw key moves the selection, from [`RawKey::nav`].
pub use gh0st_core::keys::Nav;
/// A key event as [`Page::raw`] gets it.
pub use gh0st_core::keys::{Key as RawKey, State as KeyState};
/// System sounds, for [`Cx::sound`].
pub use gh0st_core::sound::Sound;
pub use gh0st_ui::ime::PinyinScheme;
pub use gh0st_ui::ime::clear_history as clear_pinyin_history;
/// What a toast or a top-bar word says about itself.
pub use gh0st_ui::theme::Tone;
pub use hit::{Pointer, PointerKind, Target};
pub use key::{Key, codes};
pub use list::{Action, Grid, List, Row, Scroll, cycle};
pub use page::{Cx, Handler, Job, JobEvent, Page, Pick, Post, Settings, Timer, Watch};
pub use portal::{PickMode, PickSpec};
pub use run::{Options, run, run_with};
pub use search::Search;
pub use slider::Slider;
pub use steps::Steps;
pub use tiles::Tiles;
pub use ui::{Header, KeyHint, Size, Ui};

/// The SDK's major version: 1 for SDK v1. What lands on the `sdk-v1`
/// branch only adds, so an app built on v1 builds and runs on every later
/// v1 (`docs/sdk.md`, Versions). The SDK tells the shell in its `hello`.
pub const SDK: u32 = 1;

/// Time as the SDK's loop keeps it.
pub mod rt {
    /// Milliseconds on the monotonic clock: what timers count in.
    pub use gh0st_core::rt::now_ms;
    /// Local time: seconds since 1970 as a [`Local`] date and time.
    pub use gh0st_core::rt::{Local, local_at};
}

/// D-Bus, for an app that serves or calls on the session bus: an MPRIS
/// player, a portal client. One connection that joins the page's loop
/// through [`Cx::watch`], with no thread.
pub mod dbus {
    pub use gh0st_dbus::address::Addr;
    pub use gh0st_dbus::message::{ALLOW_INTERACTIVE, NO_AUTO_START, NO_REPLY};
    pub use gh0st_dbus::{Conn, Error, Kind, MAX_MESSAGE, Message, Result, Ty, Value};

    /// The bus itself and the interfaces every object has.
    pub mod bus {
        pub use gh0st_dbus::bus::{
            INTROSPECTABLE, NAME, PATH, PEER, PROPERTIES, PROPERTIES_XML, add_match, changed,
            introspect, own, peer,
        };

        /// The standard error names.
        pub mod err {
            pub use gh0st_dbus::bus::err::{
                ACCESS_DENIED, FAILED, INVALID_ARGS, LIMITS, NAME_HAS_NO_OWNER, NOT_SUPPORTED,
                READ_ONLY, SERVICE_UNKNOWN, UNKNOWN_INTERFACE, UNKNOWN_METHOD, UNKNOWN_OBJECT,
                UNKNOWN_PROPERTY,
            };
        }
    }
}

/// What `gh0st-app-c`, the C library in this repo, needs past the
/// promised surface. Hidden and outside the promise: it moves with that
/// library, which is built from the same commit.
#[doc(hidden)]
pub mod embed {
    use crate::{Job, Options, Page, Timer, Watch};
    use std::ffi::OsString;

    /// Runs the app with `args`, the program's name left out, and returns
    /// its exit code.
    pub fn run(page: Box<dyn Page>, opts: Options, args: &[OsString]) -> i32 {
        crate::run::run_args(page, opts, args)
    }

    /// Whether `Command::keys` takes `spec`: it asserts in debug builds.
    pub fn keys_ok(spec: &str) -> bool {
        crate::command::keys_ok(spec)
    }

    pub fn timer_id(t: Timer) -> u64 {
        t.0
    }

    pub fn timer(id: u64) -> Timer {
        Timer(id)
    }

    pub fn job_id(j: Job) -> u64 {
        j.0
    }

    pub fn watch_id(w: Watch) -> u64 {
        w.0
    }

    pub fn watch(id: u64) -> Watch {
        Watch(id)
    }
}

/// Everything a page needs: `use gh0st_app::prelude::*;`.
pub mod prelude {
    pub use crate::{
        Action, Answer, Bars, Chip, Command, Commands, Cx, Dialog, Edit, Form, Grid, Header, Job,
        JobEvent, Key, KeyHint, List, Page, Pointer, PointerKind, Row, Scroll, Search, Size, Sound,
        Step, Steps, Target, TextField, Timer, Tone, Ui, Watch,
    };
}
