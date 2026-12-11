# Apps on M5's LVGL template

M5's [Template](https://github.com/CardputerZero/Template) is a C++ app on
LVGL 9.5 with CMake and CPack. Many Store apps start from it. Built as it
comes, it breaks five rules. Fix each one before you ship. Paths below
are the template's.

`tools/gh0st-app-check` finds the first four in the source folder. The
fifth shows when you check the built `.deb`.

## 1. The screen: `/dev/fb0` at build time

`src/app/app.cpp` opens `APP_FRAMEBUFFER_DEVICE`, which is `/dev/fb0`
unless the build sets it. The number changes between boots and setups,
and on Gh0st OS the panel is `/dev/fb_lcd`. Read it at run time:

```cpp
const char* fb = std::getenv("LV_LINUX_FBDEV_DEVICE");
if (!fb || !*fb) fb = "/dev/fb_lcd";
if (lv_linux_fbdev_set_file(display, fb) != LV_RESULT_OK) { /* ... */ }
```

## 2. The keys: every event device

With no `APP_KEY_INPUT_DEVICE`, `src/platform/linux_input.cpp` opens every
`/dev/input/event*` that has arrow keys. On Gh0st OS with the `keyboard`
permission that can catch a gamepad or a second keyboard. Open the
launcher's keyboard first:

```cpp
const char* candidates[] = {
    std::getenv("LV_LINUX_KEYBOARD_DEVICE"),
    "/dev/input/cardputer-zero-internal",
    "/dev/input/by-path/platform-3f804000.i2c-event",
};
for (const char* path : candidates) {
    if (path && *path) {
        if (auto* indev = try_create_keypad(path)) { /* use it */ return; }
    }
}
// Scan /dev/input only if none of them opened.
```

Never call `EVIOCGRAB` on it.

## 3. The fonts: no package, no fallback

`src/app/asset_manager.cpp` loads
`/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc` and
`NotoSansCJK-Medium.ttc`, but the CPack `Depends` in
`cmake/cm0-package.cmake` names neither package. When the file is
missing, `load_standard_font` returns `nullptr`. A label given a null
font fails `LV_ASSERT_NULL`, and LVGL's default assert handler is
`while(1);`: the app hangs on a frozen screen.

Fix all three parts:

1. **Depend on the font.** Add `fonts-noto-cjk` to `APP_DEBIAN_DEPENDS`.
2. **Use Bold, not Medium.** `NotoSansCJK-Bold.ttc` is in
   `fonts-noto-cjk`. Medium needs `fonts-noto-cjk-extra`, 215 MB more.
3. **Never return null.** Fall back to the built-in Montserrat the file
   already picks in `fallback_font`:

   ```cpp
   const lv_font_t* AssetManager::load_standard_font(uint32_t size, StandardFontWeight weight) {
       // ...
       auto* font = load_font(path, size);
       if (!font) return fallback_font(size);
       font->fallback = fallback_font(size);
       return font;
   }
   ```

   Make the return type `const lv_font_t*` in `asset_manager.h` and in
   the callers that keep it. LVGL's style setters take a const font
   already.

Then make a failed assert end the app, so a bug can't hang it. In
`src/config/lv_conf_cm0.h`:

```c
#define LV_ASSERT_HANDLER_INCLUDE <stdlib.h>
#define LV_ASSERT_HANDLER abort();
```

## 4. The loop: 200 wakeups a second

The main loop in `src/app/app.cpp` is:

```cpp
while (running) {
    lv_timer_handler();
    lv_delay_ms(5);
}
```

It wakes the CPU 200 times a second, idle or not. LVGL already says when
it needs to run next, and pauses its redraw timer when nothing changed.
Sleep until then, and wake early for a key or a signal:

```cpp
#include <poll.h>
#include <signal.h>
#include <sys/signalfd.h>

sigset_t set;
sigemptyset(&set);
sigaddset(&set, SIGTERM);
sigaddset(&set, SIGINT);
sigprocmask(SIG_BLOCK, &set, nullptr);
int sig = signalfd(-1, &set, SFD_CLOEXEC);

lv_indev_set_mode(keypad, LV_INDEV_MODE_EVENT);  // read on demand, not on a timer

pollfd fds[2] = {{keypad_fd, POLLIN, 0}, {sig, POLLIN, 0}};
while (running) {
    uint32_t next = lv_timer_handler();
    int timeout = next == LV_NO_TIMER_READY ? -1 : static_cast<int>(next);
    if (poll(fds, 2, timeout) > 0) {
        if (fds[1].revents & POLLIN) break;           // SIGTERM: save, then exit
        if (fds[0].revents & POLLIN) lv_indev_read(keypad);
    }
}
```

`keypad` and `keypad_fd` live in `src/platform/linux_input.cpp`, in the
`EvdevKeypad` that `create_keypad_from_fd` makes: have `init_key_input`
hand both back to `app.cpp`. The desktop build (`USE_DESKTOP`) has no
keypad fd: keep its old loop under `#if USE_DESKTOP`. In event mode LVGL
reads a keypad only when you call `lv_indev_read`, so its own long press
and key repeat stop. If the app uses them, switch the keypad to
`LV_INDEV_MODE_TIMER` while a key is down and back to event mode when
every key is up.

Check: `top` shows the app at 0.0% while you don't type.

## 5. Shared names

The template installs its icon as `share/images/template.png` and its
config as `/etc/template-app.conf`. Two apps from the template would
then own the same file, and apt refuses the second. Name every file
after your package: `share/images/<package>.png`,
`/etc/<package>.conf`, and set `Icon=` to match. The checker flags any
file in a shared folder that doesn't start with the package name.

## The rest of the rules

- Write only under `$HOME`: the template keeps settings in
  `$XDG_CONFIG_HOME` or `~/.config`, which is right.
- Exit within 3 s of SIGTERM (point 4 handles it).
- Put every library the binary links in `Depends`. The checker reads
  them from the binary.
- Everything else in `SKILL.md`, the rules and Before you ship.
