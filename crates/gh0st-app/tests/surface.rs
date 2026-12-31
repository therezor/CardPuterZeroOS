//! SDK v1's promise, item by item: each `gfx`, `rt` and `dbus` item, and
//! each foreign type an SDK signature hands back, named through
//! `gh0st_app`. Taking one away breaks this build. The functions never
//! run: compiling them is the test. Items hidden from the docs (`embed`,
//! `Settings::config`, the Desktop's `Cx::in_use`, `takes_mouse`,
//! `lock_device`, `unlock_device`) are outside the promise, so none is
//! named here.
#![allow(dead_code, unused_variables, clippy::type_complexity)]

use gh0st_app::dbus;
use gh0st_app::gfx;

fn gfx_root(c: &gh0st_app::gfx::Canvas, t: &gh0st_app::gfx::Theme) {
    let _: gfx::Color = gfx::color::rgb(1, 2, 3);
    let _: gfx::Rect = gfx::geom::Rect::new(0, 0, 1, 1);
    let _: gfx::Font = t.f.body;
    let _: Result<gfx::Image, String> = gfx::image::Image::from_png(&[], 16);
    let _: &gfx::canvas::Canvas = c;
}

fn gfx_canvas(c: &mut gfx::Canvas) {
    let b: Option<std::rc::Rc<gfx::canvas::Backdrop>> = c.set_backdrop(None);
    let m: Option<gfx::canvas::Mask4> = None;
}

fn gfx_color() {
    let c: gfx::color::Color = gfx::color::hex("#102030");
    let _: Option<gfx::Color> = gfx::color::parse_hex("#fff");
    let _: [u8; 3] = gfx::color::to_rgb8(c);
    let _: gfx::Color = gfx::color::blend(c, c, 128);
    let _: gfx::Color = gfx::color::mix(c, c, 128);
    let _: f32 = gfx::color::luminance(c);
    let _: f32 = gfx::color::contrast(c, c);
}

fn gfx_text(t: &gfx::Theme) {
    let f: gfx::font::Font = t.f.small;
    let b: &gfx::font::BakedFont = f;
    let g: &[gfx::font::Glyph] = b.glyphs;
    let _: Vec<String> = gfx::text::wrap(f, "a b", 40);
    let _: Vec<String> = gfx::text::wrap_max(f, "a b", 40, 2);
}

fn gfx_icon(c: &mut gfx::Canvas) {
    let m: Option<gfx::icon::Mask> = gfx::icon::icon("folder", gfx::icon::IconSize::Small);
    let _: i32 = gfx::icon::draw(c, "folder", gfx::icon::IconSize::Small, 0, 0, 0);
}

fn gfx_theme(t: &gfx::Theme) {
    let _: &gfx::theme::Theme = t;
    let p: gfx::theme::Palette = t.c;
    let m: gfx::theme::Metrics = t.m;
    let f: gfx::theme::Fonts = t.f;
    let l: gfx::theme::Lesson = m.lesson;
    let _: gfx::Color = p.tone(gfx::theme::Tone::Ok);
    let _: gfx::Color = p.syntax(gfx::theme::Syntax::Keyword);
    let _: &[gfx::theme::Palette] = gfx::theme::PALETTES;
    let _: gfx::theme::Metrics = gfx::theme::CARDPUTER;
    let _: &[gfx::theme::TermFace] = gfx::theme::TERM_TERMINUS;
    let _: gh0st_app::Tone = gfx::theme::Tone::Info;
}

fn gfx_cells() {
    let g: gfx::cells::CellGrid = gfx::cells::CellGrid::sized(0);
    let _: fn(
        &gfx::cells::CellGrid,
        &mut gfx::Canvas,
        gfx::font::Font,
        gfx::Rect,
        &str,
        gfx::Color,
    ) = gfx::cells::CellGrid::draw_in;
    let _: gfx::cells::CellGrid = gfx::cells::CellGrid::of(&gfx::theme::TERM_TERMINUS[0]);
}

fn gfx_widgets(c: &mut gfx::Canvas, t: &gfx::Theme, ui: &mut gh0st_app::Ui) {
    gfx::widgets::caret(c, t, 0, 0, 10, true);
    gfx::widgets::scrollbar(c, t, gfx::Rect::new(0, 0, 10, 10), 0, 1, 2);
    let item = gfx::widgets::AppItem {
        label: "A",
        note: "",
        visual: gfx::widgets::Visual::Letter { ch: 'A', tint: 0 },
        pinned: false,
        count: 0,
        tag: None,
    };
    ui.apps(&gh0st_app::List::new(), &[item]);
    let (_, _, look): (&str, &str, gfx::widgets::Look) = gh0st_app::Chip::new("x", "X").parts();
}

fn rt() {
    let _: u64 = gh0st_app::rt::now_ms();
    let l: gh0st_app::rt::Local = gh0st_app::rt::local_at(0);
    let _: (i32, i32, usize, u32, u32, u32) = (l.year, l.yday, l.month, l.day, l.hour, l.minute);
}

fn dbus_items() -> dbus::Result<()> {
    let mut c: dbus::Conn = dbus::Conn::session()?;
    let _: dbus::Result<dbus::Conn> = dbus::Conn::open(&dbus::Addr::Path("/x".into()));
    let m: dbus::Message = dbus::Message::call(dbus::bus::NAME, dbus::bus::PATH, "a.b", "C")
        .arg(dbus::Value::str("x"))
        .flags(dbus::NO_REPLY | dbus::NO_AUTO_START | dbus::ALLOW_INTERACTIVE);
    let _: dbus::Kind = m.kind;
    let _: dbus::Ty = dbus::Value::Bool(true).ty();
    let _: usize = dbus::MAX_MESSAGE;
    let e: Option<dbus::Error> = None;
    let _: dbus::Result<bool> = dbus::bus::own(&mut c, "org.example.App");
    let _: dbus::Result<()> = dbus::bus::add_match(&mut c, "type='signal'");
    let _: Option<dbus::Message> = dbus::bus::peer(&m);
    let _: String = dbus::bus::introspect(&[dbus::bus::PROPERTIES_XML], &[]);
    let _: dbus::Message = dbus::bus::changed("/p", "a.b", Vec::new());
    let _ = [
        dbus::bus::INTROSPECTABLE,
        dbus::bus::PEER,
        dbus::bus::PROPERTIES,
        dbus::bus::err::ACCESS_DENIED,
        dbus::bus::err::FAILED,
        dbus::bus::err::INVALID_ARGS,
        dbus::bus::err::LIMITS,
        dbus::bus::err::NAME_HAS_NO_OWNER,
        dbus::bus::err::NOT_SUPPORTED,
        dbus::bus::err::READ_ONLY,
        dbus::bus::err::SERVICE_UNKNOWN,
        dbus::bus::err::UNKNOWN_INTERFACE,
        dbus::bus::err::UNKNOWN_METHOD,
        dbus::bus::err::UNKNOWN_OBJECT,
        dbus::bus::err::UNKNOWN_PROPERTY,
    ];
    Ok(())
}

/// What SDK signatures hand back, nameable through `gh0st_app`.
fn signatures(cx: &mut gh0st_app::Cx, ui: &mut gh0st_app::Ui, k: &gh0st_app::RawKey) {
    let _: &gfx::Theme = cx.theme();
    let _: &mut gfx::Canvas = ui.canvas();
    let _: gfx::Rect = ui.area();
    let _: Option<gh0st_app::Nav> = k.nav(true);
    let _: gh0st_app::KeyState = k.state;
    let _: gh0st_app::Tiles = gh0st_app::Tiles::fitting(&gfx::theme::CARDPUTER);
    let _: Result<(dbus::Conn, gh0st_app::portal::Question), String> = gh0st_app::portal::take(1);
    let taken: Result<(dbus::Conn, String, String), String> = gh0st_app::portal::take_uri(1);
    if let Ok((mut conn, ..)) = taken {
        let _: Result<(), String> = gh0st_app::portal::done_uri(&mut conn, 1);
    }
    cx.open_uri("https://example.com");
    let r: std::io::Result<(gh0st_app::sidecar::Link, gh0st_app::frames::Ring)> =
        gh0st_app::sidecar::inherited(gh0st_app::sidecar::Env {
            link: "A",
            ring: "B",
        });
    let mut kr = gh0st_app::secret::Keyring::connect();
    let _: Result<Option<String>, String> = kr.prompt(Some(&dbus::Value::str("/")));
    let p = gh0st_app::Post {
        count: 3,
        tone: gh0st_app::Tone::Warning,
        open: Some("updates".into()),
        ..gh0st_app::Post::default()
    };
    cx.post_with("tag", "Title", "Body", p);
    let d = gh0st_app::testing::Driver::new(Blank);
    let n: Vec<gh0st_app::testing::Notice> = d.notices();
    let _: u32 = gh0st_app::SDK;
}

fn net_tools(cx: &mut gh0st_app::Cx, d: &mut gh0st_app::testing::Driver) {
    let _: gh0st_app::Job = cx.net_tool(&["nmap"]);
    let _: gh0st_app::Job = cx.net_tool_on("wlan1", true, &["airodump-ng"]);
    let _: std::path::PathBuf = cx.net_tool_folder();
    let f: std::io::Result<gh0st_app::testing::FakeNetTools> =
        gh0st_app::testing::FakeNetTools::new("pw")
            .tool("nmap", "", 0)
            .without_grant()
            .grace()
            .start();
    if let Ok(f) = f {
        d.net_tools(&f);
        let _: &std::path::Path = f.path();
        let c: Vec<gh0st_app::testing::NetToolCall> = f.calls();
        let _ = (&c[0].argv, &c[0].iface, c[0].monitor, c[0].password);
    }
}

struct Blank;

impl gh0st_app::Page for Blank {
    fn title(&self) -> &str {
        ""
    }
    fn draw(&self, _: &mut gh0st_app::Ui) {}
}

#[test]
fn the_sdk_is_v1() {
    assert_eq!(gh0st_app::SDK, 1);
}
