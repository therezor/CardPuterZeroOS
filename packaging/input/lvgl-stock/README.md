# Store LVGL text input

The Shell automatically offers system Pinyin to ARM64 Store apps with
compatible LVGL 9.5 textareas. It checks the original executable for
the public LVGL interfaces and loads the bridge in the app's usual
sandbox. The app's **Input methods** setting still applies, and apps
with their own system text protocol client use that connection.

The bridge resolves public LVGL symbols in the app's own ELF symbol
table. It watches the visible focused textarea and inserts committed
UTF-8 through `lv_textarea_add_text` on the UI thread. Passwords,
restricted textareas, and ambiguous focus do not accept commits.
The app still handles navigation, Enter, and saving.

Standard LVGL labels and textareas use the system Z Labs 12 px or 16 px
font for CJK, with Noto Sans SC for missing glyphs. The original fonts
still provide Latin text, icons, and line metrics. The bridge uses
the app's existing font renderer. TaskZero reads the system fonts through
Tiny TTF and ZeroGM uses FreeType.

The system package builds the bridge and compatibility probe using its
pinned LVGL 9.5 headers. To build them separately on ARM64 Linux:

```sh
cmake -S packaging/input/lvgl-stock -B build/lvgl-stock \
  -DCMAKE_BUILD_TYPE=Release -DLVGL_SOURCE_DIR=/path/to/lvgl-9.5
cmake --build build/lvgl-stock
DESTDIR=/path/to/staging cmake --install build/lvgl-stock --prefix /usr
```

TaskZero 1.0.1-1 and ZeroGM 1.0.0-rev1 use the automatic path. The same
bridge works across updates that retain the required editor interfaces
and ELF symbols.
