# Browser

The web on a small screen, on WPE WebKit. A page is laid out as on a
computer, 960 x 510, three screens wide and tall. It shows whole, or close
up at its real size. The device's own pointer moves over it.

```sh
gh0st-browser [URL]
cargo run -p gh0st-browser --example mockups   # writes mockups/browser/*.png
```

## Keys

| Key | Does |
| --- | --- |
| Arrows, or a mouse | Move the pointer. Past the edge, the page scrolls |
| Enter | Opens what is under the pointer |
| Tab | Next link |
| 5, 7 | The whole page, close up |
| `/` or 6 | Search or address |
| Space, `w` | Page down, page up |
| `r`, `n` | Reload or stop, forward |
| `b`, `t`, `o` | Bookmark, tabs, open the link in a new tab |
| `p`, Ctrl P | Mobile site for this site, or for every site |
| `v`, `l` | Reader, Lite |
| `k`, `s`, `m` | Play, full screen, save and open in Media |
| Ctrl F | Find in the page |
| Esc | The whole page, then back |

- Whole, a frame around the pointer shows what the screen reads close up.
- Close up, Fit text to the screen narrows columns of text to its width.
- Enter on a field opens it across the screen to type in. Tab goes on to
  the next field, and Enter sends the form. A page that wants keys of its
  own gets them from Send keys to the page.
- Lite leaves out a site's scripts and pictures. Reader shows the text of
  an article alone.
- A page's dialogs, lists, dates, files and downloads are the OS's own.

## How it is built

- `gh0st-browser` is the screen, the keys and the pointer. `gh0st-webd`, a
  C++ helper (`webd/`), runs WebKit. They talk over a socket pair
  (`src/proto.rs`) and share pictures through a frame ring. `src/fake.rs`
  stands in for the helper on a host.
- The pointer never waits for the page. An arrow steps at once, and held it
  glides (`src/cursor.rs`).
- A page 80 ms late with a scroll has its last picture moved on by the
  helper. What isn't painted yet is plain. A held key runs half a screen
  ahead at most, then waits.
- `webd/paint.cpp` turns a page into the panel's RGB565. It mixes the
  colours the panel doesn't have from two it has, and sharpens the whole
  page a little, so small letters stay dark.
- Drawing is on the CPU. The GPU takes longer to start and to read back
  than the page takes to paint.

## Memory

- One page is live. Another tab is an address and what the helper kept of
  it, so 20 tabs cost files, not memory.
- Behind another app, the page sleeps when memory runs short and loads
  again when it is looked at. In front, it goes only when 32 MB are left.
- JavaScript is compiled, with a small heap and only for code that runs a
  lot. WebGL, Web Audio, WebRTC and service workers are off.
- Sites are asked for less motion. A video loads nothing before it is
  played.

## Privacy

- The helper runs in a box (`src/jail.rs`). It sees the system read-only,
  its own folder and Downloads: none of the user's other files, no bus, no
  microphone. WebKit puts each page in a box of its own inside it.
- Ads and trackers are blocked by server, from EasyList and EasyPrivacy
  (`filters/build.py`, `webd/block.c`). Block ads turns it off for a site.
- Other sites' trackers get no cookies (WebKit's tracking prevention).
- A private tab shares nothing with the others and is never written down.
- Passwords live in the keyring, over https only, never a private tab's.
- The app keeps the last 500 pages and the bookmarks in its own folder.
  Clear history empties it.

## The engine

`gh0st-webkit` is WPE WebKit cut to what the device uses, built by
`os/webkit/build.sh` (`.github/workflows/webkit.yml`). It takes hours, so a
release named `webkit-VERSION` holds the result, and `os/lock.json` pins it.
The package repacks that file.

- `os/webkit/patches` holds our changes, each with its reason.
- A profile pinned beside it says what pages run. That is built for speed
  and the rest for size. `build.sh` says how to make a new one.
- A change to the build or the patches needs a new release with the next
  number, and both pins in the lock moved to it.

## Tests

- `cargo test -p gh0st-browser` runs the app over the fake helper.
- `examples/live.rs` runs the real helper on the pages in `tests/pages`,
  served by `tests/serve.py`: `pages`, `desk`, `busy`, `asks`, `tabs`,
  `save` and `media`.
- `make -C webd check` checks the painting on pictures it makes.

## Limits

- A big site takes seconds to load and can take a second to answer a
  scroll while its scripts run.
- The largest sites need more memory than the device has. Lite opens many
  of them.
- No DRM video, no extensions, no printing.
