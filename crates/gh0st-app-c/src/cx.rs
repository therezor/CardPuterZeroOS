//! `gh0st_cx`: what a page asks of the app during an event.

use crate::abi::{self, Str, versioned};
use crate::page::{CPage, VTable};
use gh0st_app::embed;
use gh0st_app::{Cx, Dialog};
use std::ffi::{c_int, c_void};
use std::path::Path;

/// A handle on the `Cx` of the hook running now, and room for the strings
/// it hands out.
pub struct CxH {
    cx: *mut Cx<'static>,
    scratch: Vec<u8>,
}

impl CxH {
    pub fn new(cx: &mut Cx) -> CxH {
        CxH {
            // The hook is the handle's whole life: the lifetime goes.
            cx: (cx as *mut Cx<'_>).cast::<Cx<'static>>(),
            scratch: Vec::new(),
        }
    }

    /// Keeps `b` until the next string this handle hands out.
    fn hand_out(&mut self, b: &[u8]) -> Str {
        self.scratch.clear();
        self.scratch.extend_from_slice(b);
        Str::of(&self.scratch)
    }
}

/// The Cx under a handle, for the hook's length.
///
/// # Safety
/// `h` is NULL or the handle given to the hook running now.
unsafe fn cx<'a>(h: *mut CxH) -> Option<(&'a mut Cx<'static>, &'a mut CxH)> {
    // SAFETY: the caller's promise; the Cx outlives the hook.
    let h = unsafe { h.as_mut() }?;
    // SAFETY: as above.
    let cx = unsafe { h.cx.as_mut() }?;
    Some((cx, h))
}

/// As [`cx`], read only.
unsafe fn cx_ref<'a>(h: *const CxH) -> Option<&'a Cx<'static>> {
    // SAFETY: the caller's promise.
    unsafe { h.as_ref()?.cx.as_ref() }
}

macro_rules! with_cx {
    ($h:expr, |$cx:ident| $body:expr) => {
        // SAFETY: an exported call takes the hook's own handle.
        if let Some(($cx, _)) = unsafe { cx($h) } {
            $body;
        }
    };
}

/// # Safety
/// `h` is the hook's handle; `vt` and `user` as `gh0st_run`'s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_push(h: *mut CxH, vt: *const VTable, user: *mut c_void) -> c_int {
    // SAFETY: the app's vtable, as documented.
    let page = unsafe { CPage::new(vt, user) };
    // SAFETY: the hook's handle.
    match (page, unsafe { cx(h) }) {
        (Some(p), Some((cx, _))) => {
            cx.push(p);
            0
        }
        // Dropping the page runs its destroy: the library owned it.
        _ => crate::run::ERR_ARG,
    }
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_back(h: *mut CxH) {
    with_cx!(h, |cx| cx.back());
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_done(h: *mut CxH) {
    with_cx!(h, |cx| cx.done());
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_quit(h: *mut CxH) {
    with_cx!(h, |cx| cx.quit());
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_redraw(h: *mut CxH) {
    with_cx!(h, |cx| cx.redraw());
}

/// # Safety
/// `h` is the hook's handle; `s` as `gh0st_str`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_toast(h: *mut CxH, s: Str) {
    with_cx!(h, |cx| cx.toast(&unsafe { s.text() }));
}

/// # Safety
/// `h` is the hook's handle; `s` as `gh0st_str`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_toast_tone(h: *mut CxH, tone: u32, s: Str) {
    with_cx!(h, |cx| cx
        .toast_tone(abi::tone_in(tone), &unsafe { s.text() }));
}

/// # Safety
/// `h` is the hook's handle; `s` as `gh0st_str`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_notify(h: *mut CxH, s: Str) {
    with_cx!(h, |cx| cx.notify(&unsafe { s.text() }));
}

/// # Safety
/// `h` is the hook's handle; `s` as `gh0st_str`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_busy(h: *mut CxH, s: Str) {
    with_cx!(h, |cx| cx.busy(&unsafe { s.text() }));
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_idle(h: *mut CxH) {
    with_cx!(h, |cx| cx.idle());
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_show_keys(h: *mut CxH) {
    with_cx!(h, |cx| cx.show_keys());
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_in_front(h: *const CxH) -> bool {
    // SAFETY: the hook's handle.
    unsafe { cx_ref(h) }.is_some_and(|cx| cx.in_front())
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_keep_awake(h: *mut CxH, on: bool) {
    with_cx!(h, |cx| cx.keep_awake(on));
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_hold_screen(h: *mut CxH, hold: bool) {
    with_cx!(h, |cx| cx.hold_screen(hold));
}

/// `gh0st_dialog`. Bools are bytes; fields only ever go on the end.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DialogC {
    pub size: usize,
    pub kind: u32,
    pub flags: u32,
    pub title: Str,
    pub line: Str,
    pub placeholder: Str,
    pub value: Str,
    pub yes: Str,
    pub no: Str,
    pub error: Str,
    pub also: Str,
}

const DANGER: u32 = 1;
const HOLD: u32 = 2;

/// The dialog a `gh0st_dialog` describes.
///
/// # Safety
/// Its strings as `gh0st_str`.
unsafe fn dialog(d: &DialogC) -> Dialog {
    // SAFETY: the app's strings, read now.
    let t = |s: Str| unsafe { s.text() };
    let line = t(d.line);
    let mut out = match d.kind {
        1 => Dialog::text(&t(d.title), &t(d.placeholder)),
        2 => Dialog::password(&t(d.title)),
        3 => Dialog::device_password(),
        _ => Dialog::confirm(&t(d.title), &line),
    };
    if d.kind != 0 && !line.is_empty() {
        out = out.line(&line);
    }
    for (s, f) in [
        (d.value, Dialog::value as fn(Dialog, &str) -> Dialog),
        (d.yes, Dialog::yes),
        (d.no, Dialog::no),
        (d.error, Dialog::error),
        (d.also, Dialog::also),
    ] {
        let s = t(s);
        if !s.is_empty() {
            out = f(out, &s);
        }
    }
    if d.flags & DANGER != 0 {
        out = out.danger();
    }
    if d.flags & HOLD != 0 {
        out = out.hold();
    }
    out
}

/// # Safety
/// `h` is the hook's handle; `d` points at a `gh0st_dialog`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_ask(h: *mut CxH, id: u32, d: *const DialogC) -> c_int {
    // SAFETY: the app's struct, as far as its size says.
    let Some(d) = (unsafe { versioned(d) }) else {
        return crate::run::ERR_ARG;
    };
    // SAFETY: the hook's handle.
    let Some((cx, _)) = (unsafe { cx(h) }) else {
        return crate::run::ERR_ARG;
    };
    // SAFETY: the dialog's strings.
    cx.ask(id, unsafe { dialog(&d) });
    0
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_asking(h: *const CxH) -> bool {
    // SAFETY: the hook's handle.
    unsafe { cx_ref(h) }.is_some_and(|cx| cx.asking())
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_after(h: *mut CxH, ms: u64) -> u64 {
    // SAFETY: the hook's handle.
    unsafe { cx(h) }.map_or(0, |(cx, _)| embed::timer_id(cx.after(ms)))
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_every(h: *mut CxH, ms: u64) -> u64 {
    // SAFETY: the hook's handle.
    unsafe { cx(h) }.map_or(0, |(cx, _)| embed::timer_id(cx.every(ms.max(1))))
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_cancel(h: *mut CxH, timer: u64) {
    with_cx!(h, |cx| cx.cancel(embed::timer(timer)));
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_to_next_minute(h: *const CxH) -> u64 {
    // SAFETY: the hook's handle.
    unsafe { cx_ref(h) }.map_or(60_000, |cx| cx.to_next_minute())
}

/// The argv a C array names.
///
/// # Safety
/// A non-null `argv` points at `argc` strings.
unsafe fn args<'a>(argv: *const Str, argc: usize) -> Vec<std::borrow::Cow<'a, str>> {
    if argv.is_null() || argc > isize::MAX as usize / size_of::<Str>() {
        return Vec::new();
    }
    // SAFETY: the caller's promise, the count in range.
    let argv = unsafe { std::slice::from_raw_parts(argv, argc) };
    // SAFETY: each a gh0st_str.
    argv.iter().map(|s| unsafe { s.text() }).collect()
}

/// # Safety
/// `h` is the hook's handle; `argv` points at `argc` strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_spawn(h: *mut CxH, argv: *const Str, argc: usize) -> u64 {
    // SAFETY: passed on.
    unsafe { gh0st_cx_spawn_with_input(h, argv, argc, std::ptr::null(), 0) }
}

/// # Safety
/// As `gh0st_cx_spawn`; a non-null `input` points at `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_spawn_with_input(
    h: *mut CxH,
    argv: *const Str,
    argc: usize,
    input: *const u8,
    len: usize,
) -> u64 {
    // SAFETY: the caller's promise.
    let owned = unsafe { args(argv, argc) };
    if owned.is_empty() || owned[0].is_empty() {
        return 0;
    }
    let argv: Vec<&str> = owned.iter().map(|a| &**a).collect();
    // SAFETY: the hook's handle.
    let Some((cx, _)) = (unsafe { cx(h) }) else {
        return 0;
    };
    let job = if input.is_null() {
        cx.spawn(&argv)
    } else {
        // SAFETY: the caller's bytes.
        let bytes = unsafe {
            Str {
                ptr: input.cast(),
                len,
            }
            .bytes()
        };
        cx.spawn_with_input(&argv, bytes)
    };
    embed::job_id(job)
}

/// # Safety
/// `h` is the hook's handle; `argv` points at `argc` strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_net_tool(h: *mut CxH, argv: *const Str, argc: usize) -> u64 {
    // SAFETY: passed on; an empty iface is none.
    unsafe { gh0st_cx_net_tool_on(h, Str::default(), false, argv, argc) }
}

/// # Safety
/// As `gh0st_cx_net_tool`; `iface` a `gh0st_str`, empty for none.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_net_tool_on(
    h: *mut CxH,
    iface: Str,
    monitor: bool,
    argv: *const Str,
    argc: usize,
) -> u64 {
    // SAFETY: the caller's promise.
    let owned = unsafe { args(argv, argc) };
    if owned.is_empty() || owned[0].is_empty() {
        return 0;
    }
    let argv: Vec<&str> = owned.iter().map(|a| &**a).collect();
    // SAFETY: the app's string.
    let iface = unsafe { iface.text() };
    // SAFETY: the hook's handle.
    let Some((cx, _)) = (unsafe { cx(h) }) else {
        return 0;
    };
    let job = if iface.is_empty() {
        cx.net_tool(&argv)
    } else {
        cx.net_tool_on(&iface, monitor, &argv)
    };
    embed::job_id(job)
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_net_tool_folder(h: *mut CxH) -> Str {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: the hook's handle.
    let Some((cx, h)) = (unsafe { cx(h) }) else {
        return Str::default();
    };
    let dir = cx.net_tool_folder();
    h.hand_out(dir.as_os_str().as_bytes())
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_watch(h: *mut CxH, fd: c_int) -> u64 {
    if fd < 0 {
        return 0;
    }
    // SAFETY: the hook's handle.
    unsafe { cx(h) }.map_or(0, |(cx, _)| embed::watch_id(cx.watch(fd)))
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_unwatch(h: *mut CxH, watch: u64) {
    with_cx!(h, |cx| cx.unwatch(embed::watch(watch)));
}

/// # Safety
/// `h` is the hook's handle; a non-null `bytes` points at `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_write(h: *mut CxH, watch: u64, bytes: *const u8, len: usize) {
    // SAFETY: the caller's bytes.
    let b = unsafe {
        Str {
            ptr: bytes.cast(),
            len,
        }
        .bytes()
    };
    with_cx!(h, |cx| cx.write(embed::watch(watch), b));
}

/// # Safety
/// `h` is the hook's handle; a non-null `out` takes the value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_get_str(h: *mut CxH, key: Str, out: *mut Str) -> bool {
    // SAFETY: the hook's handle.
    let Some((cx, h)) = (unsafe { cx(h) }) else {
        return false;
    };
    // SAFETY: the app's key.
    let Some(v) = cx
        .settings()
        .get_str(&unsafe { key.text() })
        .map(str::to_owned)
    else {
        return false;
    };
    let s = h.hand_out(v.as_bytes());
    // SAFETY: the caller's out pointer.
    if let Some(out) = unsafe { out.as_mut() } {
        *out = s;
    }
    true
}

/// # Safety
/// `h` is the hook's handle; a non-null `out` takes the value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_get_int(h: *mut CxH, key: Str, out: *mut i64) -> bool {
    // SAFETY: the hook's handle and the app's key.
    let v = unsafe { cx(h) }.and_then(|(cx, _)| cx.settings().get_int(&unsafe { key.text() }));
    // SAFETY: the caller's out pointer.
    match (v, unsafe { out.as_mut() }) {
        (Some(v), Some(out)) => {
            *out = v;
            true
        }
        (v, _) => v.is_some(),
    }
}

/// # Safety
/// `h` is the hook's handle; a non-null `out` takes the value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_get_bool(h: *mut CxH, key: Str, out: *mut bool) -> bool {
    // SAFETY: the hook's handle and the app's key.
    let v = unsafe { cx(h) }.and_then(|(cx, _)| cx.settings().get_bool(&unsafe { key.text() }));
    // SAFETY: the caller's out pointer.
    match (v, unsafe { out.as_mut() }) {
        (Some(v), Some(out)) => {
            *out = v;
            true
        }
        (v, _) => v.is_some(),
    }
}

/// # Safety
/// `h` is the hook's handle; strings as `gh0st_str`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_set_str(h: *mut CxH, key: Str, value: Str) {
    with_cx!(h, |cx| cx
        .settings()
        .set_str(&unsafe { key.text() }, &unsafe { value.text() }));
}

/// # Safety
/// `h` is the hook's handle; `key` as `gh0st_str`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_set_int(h: *mut CxH, key: Str, value: i64) {
    with_cx!(h, |cx| cx.settings().set_int(&unsafe { key.text() }, value));
}

/// # Safety
/// `h` is the hook's handle; `key` as `gh0st_str`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_set_bool(h: *mut CxH, key: Str, value: bool) {
    with_cx!(h, |cx| cx
        .settings()
        .set_bool(&unsafe { key.text() }, value));
}

/// # Safety
/// `h` is the hook's handle; `key` as `gh0st_str`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_remove(h: *mut CxH, key: Str) {
    with_cx!(h, |cx| cx.settings().remove(&unsafe { key.text() }));
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_data_dir(h: *mut CxH) -> Str {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: the hook's handle.
    let Some((cx, h)) = (unsafe { cx(h) }) else {
        return Str::default();
    };
    let dir = cx.data_dir();
    h.hand_out(dir.as_os_str().as_bytes())
}

/// # Safety
/// `h` is the hook's handle; strings as `gh0st_str`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_post(h: *mut CxH, tag: Str, title: Str, body: Str) {
    // SAFETY: the app's strings.
    let (tag, title, body) = unsafe { (tag.text(), title.text(), body.text()) };
    with_cx!(h, |cx| cx.post(&tag, &title, &body));
}

/// # Safety
/// `h` is the hook's handle; `tag` as `gh0st_str`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_unpost(h: *mut CxH, tag: Str) {
    with_cx!(h, |cx| cx.unpost(&unsafe { tag.text() }));
}

/// # Safety
/// `h` is the hook's handle; `name` as `gh0st_str`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_open(h: *mut CxH, name: Str) {
    with_cx!(h, |cx| cx.open(&unsafe { name.text() }));
}

/// # Safety
/// `h` is the hook's handle; `path` points at its bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_open_file(h: *mut CxH, path: Str) {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: the app's bytes: a path need not be UTF-8.
    let p = Path::new(std::ffi::OsStr::from_bytes(unsafe { path.bytes() }));
    if !p.as_os_str().is_empty() {
        with_cx!(h, |cx| cx.open_file(p));
    }
}

/// # Safety
/// `h` is the hook's handle; a non-null `bytes` points at `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_copy(h: *mut CxH, bytes: *const u8, len: usize) -> bool {
    // SAFETY: the caller's bytes.
    let b = unsafe {
        Str {
            ptr: bytes.cast(),
            len,
        }
        .bytes()
    };
    // SAFETY: the hook's handle.
    unsafe { cx(h) }.is_some_and(|(cx, _)| cx.copy(b))
}

/// # Safety
/// `h` is the hook's handle; a non-null `out` takes the text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_paste(h: *mut CxH, out: *mut Str) -> bool {
    // SAFETY: the hook's handle.
    let Some((cx, h)) = (unsafe { cx(h) }) else {
        return false;
    };
    let Some(b) = cx.paste() else {
        return false;
    };
    let s = h.hand_out(&b);
    // SAFETY: the caller's out pointer.
    if let Some(out) = unsafe { out.as_mut() } {
        *out = s;
    }
    true
}

/// # Safety
/// `h` is the hook's handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh0st_cx_sound(h: *mut CxH, sound: u32) {
    if let Some(s) = abi::sound_in(sound) {
        with_cx!(h, |cx| cx.sound(s));
    }
}
