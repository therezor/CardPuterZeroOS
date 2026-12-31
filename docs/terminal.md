# The terminal

`gh0st-term`, in `crates/gh0st-term`. It replaces stock APPLaunch's built-in
CLI page and runs `Terminal=true` apps (`apps.md`).

## On the screen

Two layouts; the menu's Grid row, or `m` in scroll mode, switches. The table gives what fits on the
panel at each size. A bigger screen fits more cells of the same size:
Fit gives programs more rows and columns, and magnify shows more of its
grid.

| Terminus | Cells | Fits, top bar on | Fits, top bar off |
|---|---|---|---|
| 12 (default) | 6x12 | 53x12 | 53x14 |
| 14 | 8x14 | 40x10 | 40x12 |
| 16 | 8x16 | 40x9 | 40x10 |
| 18 | 10x18 | 32x8 | 32x9 |
| 20 | 10x20 | 32x7 | 32x8 |

Terminus is a bitmap face: every pixel is on or off, so text stays sharp.
Anti-aliased faces blur on the panel, as nothing hints them; JetBrains
Mono and Fixed were tried and dropped. Box drawing, blocks,
braille and powerline arrows and rounded caps are drawn per cell, so lines
join at any size.

Nerd Font icons are baked for the set yazi's theme uses (285 of them, list
and licences in `assets/fonts/nerd`). They are anti-aliased: at 6x12, 1-bit
icons fall apart. An icon draws across its cell and the blank after it, as
in kitty and WezTerm. With no blank after it, the middle of the icon shows
in one cell. Icons outside the set draw as boxes.

- **Magnify** (default). Programs see a fixed grid, 80x24 by default
  (Settings: Magnify grid). The screen shows part of it, follows the cursor,
  and pans. Zooming changes only the text size: nothing reflows and
  full-screen programs don't redraw. A line on an edge says more is beyond
  it.
- **Fit.** Programs see what fits at the current size. A zoom reflows the
  text: lines that autowrapped join and wrap again at the new width.

Scrolled back into history, the scroll mark every app's lists have shows
on the right edge: where the screen is among the lines kept.

## Keys

Typing goes to the program as xterm sends it: Ctrl with letters and symbols
(Ctrl+[ is Esc), Alt as an Esc prefix, modifiers on arrows, Home, End,
PgUp, PgDn, Insert, Delete and F1 to F12. Per M5Stack's driver source the
keyboard's Fn layer gives those: Fn+1..0 are F1 to F10, Fn+O and Fn+P F11
and F12, Fn+K Home, Fn+N End, Fn+L and Fn+M PgUp and PgDn, Fn+B Insert,
Fn+Backspace Delete. Not measured on the device yet.

- Fn+Tab is the switcher. The program never gets that Tab.
- **Fn+Space enters scroll mode, and leaves it.** Fn is sticky, so that is
  two taps. No program reads Fn.
- **Fn+V enters select mode, and leaves it.**
- Fn+R and Fn+T make the text smaller and larger while typing.
- Shift+Fn+L (Shift+PgUp) enters scroll mode a page back. Shift+Fn+M pages
  forward.
- **Esc tapped while typing opens the menu.** Its first row, Send Esc,
  sends Esc to the program, and Close app is its last. A program also gets Esc from
  **Fn+Esc**, or Ctrl+[. The first run says so. In scroll mode, find and
  select, Esc steps back out.
- Holding Esc 3 s makes the shell close the terminal, as every app.

**An Esc tap opens the menu**, and so does 8 in Help (Fn+H). Rows, most used first:

| Group | Row | Key |
|---|---|---|
| View | Send Esc | Fn+Esc |
| | Scroll mode, a switch | Fn+Space |
| | Select mode, a switch | Fn+V |
| | Text size `‹ 6x12 ›` | `r` `t` |
| | Grid `‹ Magnify 80x24 ›` | `m` |
| | Find, Paste | `n` `p` |
| Tabs | New tab, Tab `‹ 1 of 2 ›`, Close tab | `o` `Tab` `w` |
| Settings | Top bar, More settings | `b`, `s` |
| App | Help, Home (under the shell), Close app | none |

Text size, Grid, Tab and Top bar change in place: Z and C step them and
the menu stays open. Enter flips Top bar and opens the full list of the
others. The other rows close the menu and act. Close tab and Close app
need Enter twice. A row's key picks it while the menu is open.

**Scroll mode.** Typing stops and letters become shortcuts. The hint bar
shows the main keys, and `h` shows them all. The menu's rows work by their
keys here too. Scroll, select and find put their keys in the bar every app
has, over rows the grid keeps, so a mode never resizes what programs see.
Find types in the search bar, with older and newer on its right as far as
they fit:

| Key | Does |
|---|---|
| f x | Scroll (Fn+F and Fn+X too) |
| z c | Pan, in magnify |
| Fn+L Fn+M | Page |
| g G | Oldest line, back to the cursor |
| u i | Previous, next shell prompt |
| r t, m, b | Text size, grid, top bar |
| n | Find: type, then Enter or Fn+F for older, Fn+X for newer, Esc when done |
| v | Select mode, below |
| p | Paste: the first 64 KB of the clipboard |
| o w, Tab 1-9 | New tab, close tab, go to a tab |
| s | More settings |
| h | Every key on one screen |
| Esc q, Fn+Space | Back to typing |

**Select mode** (Fn+V, or `v` in scroll mode). A cursor of its own starts on
the terminal's cursor, or on the match found. The program's output waits
meanwhile, so the text holds still; nothing is lost.

| Key | Does |
|---|---|
| f x, z c | Up, down, left, right. Left and right run on to the next row |
| Z C | A word left, right |
| Fn+L Fn+M | Page |
| g G | Oldest line, back to the cursor |
| Space | Start the selection here |
| l | Whole lines, or characters again. With no start, the head's line starts it |
| Enter | Copy, and back to typing |
| Esc, Fn+V | Back to typing |

Prompt jumps need the shell to mark its prompt with OSC 133. For bash:

```sh
PS1='\[\e]133;A\a\]'"$PS1"
```

## Settings

The menu's More settings, or `s` in scroll mode. Saved in `~/.config/cardputerzero/config.json`:

| Key | Values | Default |
|---|---|---|
| `gh0st.term.zoom` | index into the face's sizes | 0 |
| `gh0st.term.mode` | `magnify`, `fit` | `magnify` |
| `gh0st.term.window` | `80x24`, `100x30`, `120x40`, `132x43` | `80x24` |
| `gh0st.term.bar` | top bar | on |
| `gh0st.term.history_kb` | history for all tabs together | 1024 |
| `gh0st.term.cursor` | `block`, `underline`, `bar` | `block` |
| `gh0st.term.alt_esc` | Alt sends Esc first | on |

## What programs can do

xterm's common set: cursor moves, erase, insert and delete, scroll regions,
SGR with 256 colours and truecolor, the alternate screen, wide chars and
combining marks, line drawing, tab stops, bracketed paste, cursor shapes,
focus reports, synchronized output (mode 2026), DSR, DA and DECRQM. In
bracketed paste, Esc is left out of the text, so nothing pasted can end the
paste early.

Programs count an emoji's width a character at a time, so the terminal draws
it that way: a skin tone, a joined family or a flag shows as its parts.

Answers to DSR, DA and DECRQM come from a budget: 4 KB at once, then 1 KB
a second. A program that floods queries and never reads the answers, such
as `cat` of a file full of them, gets a few, as in xterm.

- OSC 0 and 2 set the title. OSC 7 tells the terminal the working directory;
  a new tab starts there.
- OSC 52 copies to the clipboard every app shares, from the tab in view
  only. It never answers a read, so a remote host can't see what you
  copied, and an empty copy, which would clear it, is ignored.
- OSC 9 and 777 notify. The bell of a tab out of sight does too. While the
  terminal runs behind another app, the shell shows these as toasts. Each
  starts with "Terminal:", and at most one goes out every 3 s, since the
  text may come from a remote host.
- Focus reports (mode 1004) go out when the terminal comes to the front or
  goes behind, and when the tab changes.
- No title reports and no mouse: a program never sees the pointer. The
  wheel scrolls back through history, three rows a notch, from typing
  too, as Shift+PgUp does; in select mode it moves the head. A mouse drag
  over the text selects it, as on a desktop: past 6 px it opens select
  mode from the cell pressed to the one under the pointer, the output held
  still, and select mode's keys copy it. Held over the top or the foot it
  moves the head a row every 40 ms, back through history. A click alone
  does nothing. A finger's drag scrolls instead, a row for each row it
  passes, as the wheel does. A press on a key printed on the bar presses
  it.
- A program that opens the panel (`/dev/fb_lcd`) and draws on it gets the
  screen: the terminal draws nothing until the program closes it, then
  draws its screen again. Stock apps run with `Terminal=true` do this.
  inotify says when the panel opens or closes, and `/proc` says whether a
  tab's program has it. Nothing polls.

### Images

Sixel. DA1 says so (`4`), which is how yazi finds it. Programs size images
from the cell size: `CSI 16 t` answers 6x12, and so does the PTY's pixel
size. That is Terminus 12's cell, so at the default text size an image
draws 1:1. At larger sizes it scales, nearest pixel, by the smaller of the
two factors: it keeps its shape and stays in its cells. The reported size
stays put when the text size changes, so magnify sends no SIGWINCH.

- An image lands at the cursor. The cursor ends on the row below it, in
  the column it started. So an image that ends on the bottom row scrolls
  the screen one line. With DECSDM (mode 80) it goes at the top left and
  the cursor stays.
- It is pinned to the cells it covers and scrolls with them. Text written
  over a cell hides the image there, which is how yazi erases one. A clear
  or a resize drops them all.
- Nothing past the screen is kept: an image is cut to the grid's pixels.
  The images of one screen hold at most two bytes per screen pixel (276 KB
  at 80x24); the oldest go first. History keeps text only.
- XTSMGRAPHICS reads give 256 colours and the grid's pixel size.
- Kitty's and iTerm2's protocols are not supported. vte drops kitty's APC
  strings, and an iTerm2 image would not fit its 4 KB OSC buffer.

## What it costs

- No timer runs while idle. With the top bar on, the clock wakes the app
  once a minute and the battery is read every 2 s (the gauge has no
  interrupt, see `hardware-facts.md`); with it off, nothing does.
- A frame redraws the grid and the flush sends only the rows that changed.
  Output is drawn once it pauses for 4 ms, so a repaint in several writes
  shows whole, and at most 20 ms after it began, so a flood still shows.
  Synchronized output holds every frame, a key's too, until it ends or
  150 ms pass. The terminal reads at most 64 KB per loop turn, so keys stay
  answered.
- A cell is 8 bytes; an 80x24 screen is 15 KB. History keeps lines, not
  rows: text plus 8 bytes per colour change, about 60 bytes for a typical
  line. The budget is for all tabs together.
- Running behind, the terminal reads and parses output and draws nothing.
- Sixel data skips vte: the decoder takes it in runs up to the ESC that
  ends it. An image costs 2 bytes and a bit per pixel.

Not measured on the device yet: see `hardware-facts.md`.
