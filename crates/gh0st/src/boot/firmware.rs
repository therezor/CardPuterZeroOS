//! The firmware's splash: a SPLASH ASM program (raspberrypi/utils,
//! `splashasm`) that `start.elf` runs before it loads the kernel, from
//! `splash_screen=` in config.txt. It draws the mark where `gh0st boot`
//! draws it, without the bar: nothing moves until `gh0st boot` adds it. The
//! firmware waits out every delay before it loads the kernel, so the
//! program has none but the panel's wake.
//!
//! The program lives in `gh0st-panel-modules`. This test writes it when
//! `GH0ST_SPLASH_WRITE=1`, and otherwise fails if it is out of date.

use gh0st_ui::canvas::Canvas;
use gh0st_ui::geom::Rect;
use gh0st_ui::theme::Theme;
use gh0st_ui::widgets;

const FILE: &str = "../../os/packages/gh0st-panel-modules/root/usr/lib/gh0st/boot/gh0st-splash.bin";

/// Version 1 of the format: M5's `start.elf` predates version 2.
const MAGIC: &[u8; 16] = b"SPLASH ASM\0\0\0\0\0\x01";
const DELAY: u8 = 0x00;
const DEFINE: u8 = 0x01;
const COMMAND: u8 = 0x10;
/// The DC pin marks every byte as data: a RAMWR's continuation.
const DATA_ONLY: u8 = 0x01;
const SWALLOW_ERRORS: u8 = 0x80;
const SPI: u8 = 0;
const I2C: u8 = 1;
/// No command carries more pixel bytes than M5's do.
const CHUNK: usize = 340;
/// Row 35 of the controller's 320 is the panel's first (the overlay's
/// `vback-porch`).
const Y_OFFSET: i32 = 35;

/// The panel's init from M5's `cardputerzero,st7789v_lcd.bin`, which the
/// kernel sends again: the colours don't shift at the handoff. Landscape
/// (MADCTL 0xA0), RGB565. Sleep out and display on are sent apart.
const INIT: &[&[u8]] = &[
    &[0x3a, 0x55],
    &[0x36, 0xa0],
    &[0xb2, 0x05, 0x05, 0x00, 0x33, 0x33],
    &[0xb7, 0x75],
    &[0xc2, 0x01, 0xff],
    &[0xc3, 0x13],
    &[0xc4, 0x20],
    &[0xbb, 0x22],
    &[0xc5, 0x20],
    &[0xd0, 0xa4, 0xa1],
    &[
        0xe0, 0xd0, 0x05, 0x0a, 0x09, 0x08, 0x05, 0x2e, 0x44, 0x45, 0x0f, 0x17, 0x16, 0x2b, 0x33,
    ],
    &[
        0xe1, 0xd0, 0x05, 0x0a, 0x09, 0x08, 0x05, 0x2e, 0x43, 0x45, 0x0f, 0x16, 0x16, 0x2b, 0x33,
    ],
    &[0x21],
];

/// M5's writes to the M5IOE1 before its own splash: they light the
/// backlight. Copied as they are.
const IOE: &[[u8; 2]] = &[[0x04, 0x02], [0x14, 0x3d], [0x06, 0x02]];

struct Program(Vec<u8>);

impl Program {
    fn new() -> Program {
        let mut b = MAGIC.to_vec();
        // SPI0: COPI 10, CIPO 9, SCLK 11, CS 8, DC 25, mode bytes and clock
        // as M5's program has them.
        b.extend_from_slice(&[DEFINE, b'S', b'P', b'I', b' ', 12, 0, 0, 0]);
        b.extend_from_slice(&[10, 9, 11, 8, 25, 1, 1, 1]);
        b.extend_from_slice(&25_000_000u32.to_le_bytes());
        // I2C1 to the M5IOE1 at 0x4F.
        b.extend_from_slice(&[DEFINE, b'I', b'2', b'C', b' ', 8, 0, 0, 0]);
        b.extend_from_slice(&[2, 3, 0x4f, 0]);
        b.extend_from_slice(&100_000u32.to_le_bytes());
        Program(b)
    }

    fn command(&mut self, out: u8, flags: u8, data: &[u8]) {
        self.0.extend_from_slice(&[COMMAND, out, flags]);
        self.0.extend_from_slice(&(data.len() as u16).to_le_bytes());
        self.0.extend_from_slice(data);
    }

    fn delay(&mut self, ms: u64) {
        self.0.push(DELAY);
        self.0
            .extend_from_slice(&((ms * 1000) as u32).to_le_bytes());
    }

    /// Sends the canvas's pixels in `r`, big-endian as the panel takes them.
    fn area(&mut self, c: &Canvas, r: Rect) {
        let (x1, y1) = (r.x + r.w - 1, r.y + Y_OFFSET + r.h - 1);
        let y0 = r.y + Y_OFFSET;
        let be = |v: i32| (v as u16).to_be_bytes();
        let caset = [0x2a, be(r.x)[0], be(r.x)[1], be(x1)[0], be(x1)[1]];
        let raset = [0x2b, be(y0)[0], be(y0)[1], be(y1)[0], be(y1)[1]];
        self.command(SPI, 0, &caset);
        self.command(SPI, 0, &raset);
        let w = c.width() as usize;
        let px = c.pixels();
        let mut bytes = Vec::with_capacity((r.w * r.h * 2) as usize);
        for y in r.y..r.y + r.h {
            let row = y as usize * w;
            for x in r.x..r.x + r.w {
                bytes.extend_from_slice(&px[row + x as usize].to_be_bytes());
            }
        }
        for (i, chunk) in bytes.chunks(CHUNK).enumerate() {
            if i == 0 {
                let mut first = vec![0x2c];
                first.extend_from_slice(chunk);
                self.command(SPI, 0, &first);
            } else {
                self.command(SPI, DATA_ONLY, chunk);
            }
        }
    }
}

fn program() -> Vec<u8> {
    let t = Theme::default();
    let mut c = Canvas::new(t.m.width, t.m.height);
    let mut p = Program::new();
    p.command(SPI, 0, &[0x11]);
    for w in IOE {
        p.command(I2C, SWALLOW_ERRORS, w);
    }
    p.delay(120);
    for cmd in INIT {
        p.command(SPI, 0, cmd);
    }
    mark(&mut c, &t);
    p.area(&c, c.bounds());
    p.command(SPI, 0, &[0x29]);
    p.0
}

/// `gh0st boot`'s first frame with the bar's place left empty.
fn mark(c: &mut Canvas, t: &Theme) -> Rect {
    let bar = widgets::splash(c, t, Some(0));
    c.fill(bar, t.c.bg);
    bar
}

/// An ST7789 that keeps only what reaches its memory, to replay a program.
struct Panel {
    mem: Vec<u16>,
    window: (i32, i32, i32, i32),
    at: (i32, i32),
    on: bool,
    delay_ms: u64,
}

impl Panel {
    fn run(bin: &[u8]) -> Panel {
        let mut p = Panel {
            mem: vec![0; 320 * 240],
            window: (0, 0, 0, 0),
            at: (0, 0),
            on: false,
            delay_ms: 0,
        };
        assert_eq!(&bin[..16], MAGIC);
        let (mut i, mut defines) = (16, Vec::new());
        let mut pending: Option<u8> = None;
        while i < bin.len() {
            match bin[i] {
                DELAY => {
                    let us = u32::from_le_bytes(bin[i + 1..i + 5].try_into().unwrap());
                    p.delay_ms += us as u64 / 1000;
                    i += 5;
                }
                DEFINE => {
                    defines.push(bin[i + 1..i + 5].to_vec());
                    i += 9 + bin[i + 5] as usize;
                }
                COMMAND => {
                    let (out, flags) = (bin[i + 1], bin[i + 2]);
                    let n = u16::from_le_bytes([bin[i + 3], bin[i + 4]]) as usize;
                    let data = &bin[i + 5..i + 5 + n];
                    i += 5 + n;
                    if defines[out as usize] != b"SPI " {
                        continue;
                    }
                    assert!(n <= CHUNK + 1, "a command of {n} bytes");
                    let data = if flags & DATA_ONLY != 0 {
                        assert_eq!(pending, Some(0x2c), "data with no RAMWR open");
                        data
                    } else {
                        pending = Some(data[0]);
                        p.command(data[0], &data[1..]);
                        &data[1..]
                    };
                    if pending == Some(0x2c) {
                        p.write(data);
                    }
                }
                op => panic!("opcode {op:#04x} at {i}"),
            }
        }
        p
    }

    fn command(&mut self, cmd: u8, d: &[u8]) {
        let be = |i: usize| u16::from_be_bytes([d[i], d[i + 1]]) as i32;
        match cmd {
            0x2a => (self.window.0, self.window.2) = (be(0), be(2)),
            0x2b => (self.window.1, self.window.3) = (be(0), be(2)),
            0x2c => self.at = (self.window.0, self.window.1),
            0x29 => self.on = true,
            _ => {}
        }
    }

    fn write(&mut self, d: &[u8]) {
        assert!(d.len().is_multiple_of(2), "half a pixel");
        for px in d.chunks(2) {
            let (x, y) = self.at;
            assert!(y <= self.window.3, "past the window");
            self.mem[y as usize * 320 + x as usize] = u16::from_be_bytes([px[0], px[1]]);
            self.at = if x == self.window.2 {
                (self.window.0, y + 1)
            } else {
                (x + 1, y)
            };
        }
    }

    fn screen(&self) -> Vec<u16> {
        let rows = (Y_OFFSET..Y_OFFSET + 170).map(|y| &self.mem[y as usize * 320..][..320]);
        rows.flatten().copied().collect()
    }
}

#[test]
fn it_draws_gh0st_boots_first_frame_without_the_bar() {
    let t = Theme::default();
    let mut c = Canvas::new(t.m.width, t.m.height);
    let bar = mark(&mut c, &t);
    let p = Panel::run(&program());
    assert!(p.on, "the display is never turned on");
    assert!(p.screen() == c.pixels(), "not the mark alone");
    widgets::splash_bar(&mut c, &t, bar, Some(0));
    let mut boot = Canvas::new(t.m.width, t.m.height);
    widgets::splash(&mut boot, &t, Some(0));
    assert!(
        c.pixels() == boot.pixels(),
        "gh0st boot redraws more than the bar"
    );
    assert_eq!(
        p.delay_ms, 120,
        "boot time it costs: the panel's wake alone"
    );
}

#[test]
fn the_shipped_program_is_current() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(FILE);
    let bin = program();
    if std::env::var_os("GH0ST_SPLASH_WRITE").is_some() {
        std::fs::write(&path, &bin).unwrap();
    }
    let shipped = std::fs::read(&path).unwrap_or_default();
    assert!(
        shipped == bin,
        "{} is out of date: GH0ST_SPLASH_WRITE=1 cargo test -p gh0st firmware",
        path.display()
    );
}
