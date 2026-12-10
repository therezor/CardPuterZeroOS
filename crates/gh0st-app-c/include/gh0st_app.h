/*
 * gh0st_app.h: SDK v1 for C, over libgh0st_app.
 *
 * The same SDK as the Rust crate gh0st-app: an app is a stack of pages,
 * each with its title, OS bars, chips, menu, keys and drawing. The library
 * runs the event loop, maps the keyboard, draws the bars, and sends only
 * the rows that changed to the panel. docs/sdk-c.md is the guide.
 *
 * The rules of the boundary:
 *
 * - Strings are UTF-8, a pointer and a length (gh0st_str), never NUL
 *   terminated. The library copies what it keeps. Bytes that are not UTF-8
 *   draw as U+FFFD.
 * - A string the library hands out stays valid until the hook it came in
 *   returns, or the next call on the same handle that hands one out.
 * - Handles given to a hook (gh0st_ui, gh0st_cx, gh0st_bars,
 *   gh0st_commands, gh0st_text) are valid only during that hook.
 * - A NULL hook does what the Rust SDK's default does.
 * - Structs the app fills start with `size`: set it to sizeof the struct.
 *   A later SDK v1 appends fields; the library reads only what `size`
 *   covers, so an app built against an older header keeps working.
 * - Enums are uint32_t. A value this header doesn't name may come from a
 *   later SDK v1: ignore it.
 * - Every call checks its pointers and lengths and does nothing on NULL.
 *   One the app owns and frees twice, or a length past its buffer, is the
 *   app's bug. A bug inside the library aborts the process: no panic or
 *   exception ever crosses into the app.
 * - One app per process, on the thread that called gh0st_run.
 *
 * SDK v1 only adds to this header: new calls, new hooks at the end of
 * gh0st_page_vtable, new fields at the end of the structs.
 */
#ifndef GH0ST_APP_H
#define GH0ST_APP_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define GH0ST_SDK_MAJOR 1

/* ---- Basics ---------------------------------------------------------- */

typedef struct gh0st_str {
    const char *ptr;
    size_t len;
} gh0st_str;

/* A string literal: GH0ST_LIT("Hello"). */
#define GH0ST_LIT(s) ((gh0st_str){(s), sizeof(s) - 1})

typedef struct gh0st_rect {
    int32_t x, y, w, h;
} gh0st_rect;

/* RGB565, as the panel takes it. */
typedef uint16_t gh0st_color;

typedef struct gh0st_ui gh0st_ui;             /* drawing, during draw */
typedef struct gh0st_cx gh0st_cx;             /* the app, during an event */
typedef struct gh0st_text gh0st_text;         /* a string a hook returns */
typedef struct gh0st_bars gh0st_bars;         /* the bars a page asks for */
typedef struct gh0st_commands gh0st_commands; /* the page's commands */
typedef struct gh0st_list gh0st_list;         /* a list's selection */
typedef struct gh0st_grid gh0st_grid;         /* a grid's selection */
typedef struct gh0st_field gh0st_field;       /* a line of text */
typedef struct gh0st_scroll gh0st_scroll;     /* a long text's scroll */

/* Tones: what a toast, a tag or a status word says about itself. */
enum {
    GH0ST_TONE_INFO = 0,
    GH0ST_TONE_OK = 1,
    GH0ST_TONE_WARNING = 2,
    GH0ST_TONE_CRITICAL = 3,
};

/* ---- Keys ------------------------------------------------------------ */

enum {
    GH0ST_KEY_NONE = 0,  /* a key this header doesn't name */
    GH0ST_KEY_UP = 1,    /* Fn+F, or F when the page isn't typing */
    GH0ST_KEY_DOWN = 2,  /* Fn+X, or X */
    GH0ST_KEY_LEFT = 3,  /* Fn+Z, or Z */
    GH0ST_KEY_RIGHT = 4, /* Fn+C, or C */
    GH0ST_KEY_ENTER = 5,
    GH0ST_KEY_BACK = 6, /* Esc, and 4 while not typing: goes to `back` */
    GH0ST_KEY_TAB = 7,
    GH0ST_KEY_BACKSPACE = 8,
    GH0ST_KEY_DELETE = 9,
    GH0ST_KEY_SOFT = 10,  /* code: the number key 5 to 7 under a chip */
    GH0ST_KEY_CHAR = 11,  /* code: the Unicode scalar typed */
    GH0ST_KEY_CTRL = 12,  /* code: the letter or digit with Ctrl */
    GH0ST_KEY_ALT = 13,   /* code: the letter or digit with Alt */
    GH0ST_KEY_OTHER = 14, /* code: the Linux input code */
};

typedef struct gh0st_key {
    uint32_t kind;
    uint32_t code;
} gh0st_key;

/* How a command was used. */
enum {
    GH0ST_STEP_OTHER = 0,
    GH0ST_STEP_RUN = 1,  /* Enter on its row, or its key */
    GH0ST_STEP_PREV = 2, /* Left on its row, or a choice's first key */
    GH0ST_STEP_NEXT = 3, /* Right, Enter on a choice, or its second key */
    GH0ST_STEP_NTH = 4,  /* n: a key from a range such as 1-9, from 0 */
};

typedef struct gh0st_step {
    uint32_t kind;
    uint32_t n;
} gh0st_step;

/* ---- What hooks receive ---------------------------------------------- */

enum {
    GH0ST_ANSWER_OTHER = 0,
    GH0ST_ANSWER_YES = 1,  /* Enter, or the held chip: text is the field */
    GH0ST_ANSWER_NO = 2,   /* Esc */
    GH0ST_ANSWER_ALSO = 3, /* the held chip of a dialog's `also` */
};

enum {
    GH0ST_JOB_OTHER = 0,
    GH0ST_JOB_LINE = 1, /* line: one line of output, no newline */
    GH0ST_JOB_DONE = 2, /* it ended: code if has_code, else a signal */
};

typedef struct gh0st_job_event {
    uint32_t kind;
    bool has_code;
    int32_t code;
    gh0st_str line;
} gh0st_job_event;

enum {
    GH0ST_POINTER_OTHER = 0,
    GH0ST_POINTER_PRESS = 1,
    GH0ST_POINTER_RELEASE = 2,
    GH0ST_POINTER_MOVE = 3,   /* a drag: the target is the press's */
    GH0ST_POINTER_WHEEL = 4,  /* wheel: notches, positive is down */
    GH0ST_POINTER_CANCEL = 5, /* the press ended with no release */
};

typedef struct gh0st_pointer {
    uint32_t kind;
    int32_t wheel;
    int32_t x, y;
    /* The page's own spot under it (gh0st_ui_hit), if has_raw. */
    bool has_raw;
    uint32_t raw;
    gh0st_rect rect;
    /* How far across its target, 0 to 1: a slider's value. */
    float fraction;
    int32_t from_x, from_y;
    bool touch;
} gh0st_pointer;

/* ---- A page ------------------------------------------------------------ */

/*
 * A page: hooks the library calls. `user` is the page's own pointer, given
 * to gh0st_run or gh0st_cx_push. The library owns it from then on and
 * calls `destroy` once when the page is gone. Copy the vtable or keep it:
 * the library copies it at once.
 *
 * Hooks that return a string fill `out` with gh0st_text_set.
 */
typedef struct gh0st_page_vtable {
    size_t size; /* sizeof(gh0st_page_vtable) */
    void (*destroy)(void *user);
    void (*title)(void *user, gh0st_text *out);
    void (*draw)(void *user, gh0st_ui *ui);
    /* The top bar: an icon by Lucide name, a context after the title, the
     * page's Help text, and one word on the right in a tone. */
    void (*icon)(void *user, gh0st_text *out);
    void (*context)(void *user, gh0st_text *out);
    void (*about)(void *user, gh0st_text *out);
    void (*status)(void *user, gh0st_text *out, uint32_t *tone);
    void (*bars)(void *user, gh0st_bars *bars);
    void (*commands)(void *user, gh0st_commands *commands);
    /* True while a text field has focus: letters and digits type. */
    bool (*typing)(void *user);
    void (*start)(void *user, gh0st_cx *cx);
    void (*stop)(void *user, gh0st_cx *cx);
    void (*covered)(void *user, gh0st_cx *cx);
    void (*uncovered)(void *user, gh0st_cx *cx);
    void (*front)(void *user, gh0st_cx *cx, bool front);
    void (*key)(void *user, gh0st_cx *cx, const gh0st_key *key);
    /* Esc or 4. Return false to stay. NULL: true. */
    bool (*back)(void *user, gh0st_cx *cx);
    void (*command)(void *user, gh0st_cx *cx, uint32_t id, const gh0st_step *step);
    void (*answer)(void *user, gh0st_cx *cx, uint32_t id, uint32_t answer, const gh0st_str *text);
    void (*timer)(void *user, gh0st_cx *cx, uint64_t timer);
    void (*job)(void *user, gh0st_cx *cx, uint64_t job, const gh0st_job_event *event);
    void (*ready)(void *user, gh0st_cx *cx, uint64_t watch);
    void (*opened)(void *user, gh0st_cx *cx, const gh0st_str *paths, size_t n);
    void (*network_changed)(void *user, gh0st_cx *cx);
    void (*low_memory)(void *user, gh0st_cx *cx, uint8_t level);
    void (*locked)(void *user, gh0st_cx *cx, bool locked);
    /* Return true to take the event, false to let the SDK act on it. */
    bool (*pointer)(void *user, gh0st_cx *cx, const gh0st_pointer *event);
} gh0st_page_vtable;

/* What gh0st_run returns besides the app's exit code (0, or 1 when it
 * could not start). `destroy` is not called on these: `user` is still the
 * caller's. */
enum {
    GH0ST_ERR_MAJOR = -1, /* the library is another SDK major */
    GH0ST_ERR_ARG = -2,   /* a NULL or short vtable */
    GH0ST_ERR_BUSY = -3,  /* an app already runs in this process */
};

/* The SDK major the library is: 1 for SDK v1. */
uint32_t gh0st_sdk_major(void);

/*
 * Runs an app whose first page is `page`, until its last page closes or
 * it is told to quit. `argv` is as main gets it, the program's name first;
 * NULL takes the process's own. `--sim DIR` runs it on a PC: keys come
 * from stdin, one per line, and frames land in DIR as PNGs.
 */
int gh0st_run_v(uint32_t major, const gh0st_page_vtable *page, void *user, int argc,
                const char *const *argv);

#define gh0st_run(page, user) gh0st_run_v(GH0ST_SDK_MAJOR, (page), (user), 0, NULL)
#define gh0st_run_args(page, user, argc, argv)                                                     \
    gh0st_run_v(GH0ST_SDK_MAJOR, (page), (user), (argc), (const char *const *)(argv))

/* Ends the running app as SIGTERM would: every page stops, top first, and
 * gh0st_run returns. Safe from any hook, even draw. */
void gh0st_quit(void);

/* Fills a hook's out string. */
void gh0st_text_set(gh0st_text *out, gh0st_str s);

/* ---- Bars and chips ---------------------------------------------------- */

enum {
    GH0ST_BARS_TOP = 0,      /* the default: the top bar and the action bar */
    GH0ST_BARS_TOP_ONLY = 1, /* for a page that takes every key */
    GH0ST_BARS_ACTIONS = 2,  /* the action bar alone */
    GH0ST_BARS_NONE = 3,     /* the whole screen */
    GH0ST_BARS_FULL = 4,     /* the whole screen, the menu chip in a corner */
};

enum {
    GH0ST_CHIP_DANGER = 1u << 0,   /* takes something away */
    GH0ST_CHIP_HOLD = 1u << 1,     /* runs once held 0.7 s: loss of data */
    GH0ST_CHIP_ARMED = 1u << 2,    /* press again to do it */
    GH0ST_CHIP_MAIN = 1u << 3,     /* the main action, not on Enter */
    GH0ST_CHIP_ON = 1u << 4,       /* a toggle that is on */
    GH0ST_CHIP_DISABLED = 1u << 5, /* faint, and its key does nothing */
    GH0ST_CHIP_BUSY = 1u << 6,     /* working on it */
};

void gh0st_bars_set(gh0st_bars *b, uint32_t kind);
/* The action bar over the page, on a translucent strip. */
void gh0st_bars_over(gh0st_bars *b);
void gh0st_bars_no_menu(gh0st_bars *b);
/* A chip over key 4 to 7. Its key arrives as GH0ST_KEY_SOFT. */
void gh0st_bars_chip(gh0st_bars *b, uint8_t key, gh0st_str icon, gh0st_str word, uint32_t flags);
/* A chip that runs command `id` instead. */
void gh0st_bars_chip_runs(gh0st_bars *b, uint8_t key, gh0st_str icon, gh0st_str word,
                          uint32_t id, uint32_t flags);
/* A key hint shown while the page types: ("Enter", "save"). */
void gh0st_bars_hint(gh0st_bars *b, gh0st_str key, gh0st_str label);

/* ---- Commands ---------------------------------------------------------- */

/*
 * A command is a menu row, its keys, a line in Help and maybe a chip. Add
 * one, then the calls after it shape that one. Key specs, groups, modes,
 * hints and chip words are kept for the life of the process, once each
 * distinct string: keep them to a fixed set.
 */
void gh0st_commands_group(gh0st_commands *c, gh0st_str name);
void gh0st_commands_action(gh0st_commands *c, uint32_t id, gh0st_str label);
void gh0st_commands_toggle(gh0st_commands *c, uint32_t id, gh0st_str label, bool on);
void gh0st_commands_choice(gh0st_commands *c, uint32_t id, gh0st_str label, gh0st_str value);
/* Keys as the keyboard shows them, split by spaces: "n", "r t", "Ctrl+s",
 * "1-9". Returns false and keeps none if a word names no key. */
bool gh0st_commands_keys(gh0st_commands *c, gh0st_str spec);
void gh0st_commands_chip(gh0st_commands *c, uint8_t key, gh0st_str icon, gh0st_str word);
void gh0st_commands_hint(gh0st_commands *c, gh0st_str word);
void gh0st_commands_mode(gh0st_commands *c, gh0st_str name, bool on);
void gh0st_commands_keys_only(gh0st_commands *c);
void gh0st_commands_repeats(gh0st_commands *c);
void gh0st_commands_confirm(gh0st_commands *c);
void gh0st_commands_closes(gh0st_commands *c);
void gh0st_commands_opens(gh0st_commands *c);
void gh0st_commands_enabled(gh0st_commands *c, bool on);

/* ---- Drawing ----------------------------------------------------------- */

/* Each call stacks below the last, inside the page's area. */
void gh0st_ui_heading(gh0st_ui *ui, gh0st_str s);
void gh0st_ui_text(gh0st_ui *ui, gh0st_str s);
void gh0st_ui_note(gh0st_ui *ui, gh0st_str s);
void gh0st_ui_section(gh0st_ui *ui, gh0st_str s);
void gh0st_ui_readout(gh0st_ui *ui, gh0st_str label, gh0st_str value);
void gh0st_ui_big(gh0st_ui *ui, gh0st_str s);
void gh0st_ui_message(gh0st_ui *ui, gh0st_str icon, gh0st_str s);
void gh0st_ui_space(gh0st_ui *ui, int32_t px);
/* A labelled bar, 0 to 100; a negative percent moves a segment at phase. */
void gh0st_ui_progress(gh0st_ui *ui, gh0st_str label, int32_t percent, uint8_t phase);

typedef struct gh0st_key_hint {
    size_t size; /* sizeof(gh0st_key_hint) */
    gh0st_str key;
    gh0st_str label;
    /* A pointer press runs this command, if runs is true. */
    bool runs;
    uint32_t command;
} gh0st_key_hint;

/* Keys and what they do, centred. */
void gh0st_ui_keys(gh0st_ui *ui, const gh0st_key_hint *keys, size_t n);
/* An icon in a tone (-1: muted), a line, a note and the keys that act. */
void gh0st_ui_notice(gh0st_ui *ui, gh0st_str icon, int32_t tone, gh0st_str text, gh0st_str note,
                     const gh0st_key_hint *keys, size_t n);

enum {
    GH0ST_ROW_TEXT = 0,   /* a label alone */
    GH0ST_ROW_LINK = 1,   /* a chevron; value adds the current value */
    GH0ST_ROW_INFO = 2,   /* value, read only */
    GH0ST_ROW_TOGGLE = 3, /* a switch: GH0ST_ROW_ON */
    GH0ST_ROW_CHOICE = 4, /* value between arrows */
    GH0ST_ROW_LEVEL = 5,  /* level: a bar and a percent */
    GH0ST_ROW_PICK = 6,   /* a check when GH0ST_ROW_ON */
    GH0ST_ROW_TAG = 7,    /* value as a word in tone */
    GH0ST_ROW_SIGNAL = 8, /* level 0 to 4 bars, a lock when GH0ST_ROW_ON */
};

enum {
    GH0ST_ROW_ON = 1u << 0,
    GH0ST_ROW_DIM = 1u << 1,    /* the icon greyed: not available yet */
    GH0ST_ROW_PLAIN = 1u << 2,  /* the icon with no tile */
    GH0ST_ROW_BLANK = 1u << 3,  /* an empty icon column */
    GH0ST_ROW_DANGER = 1u << 4, /* the icon in the critical colour */
    GH0ST_ROW_ARMED = 1u << 5,  /* "Press again" on its right */
    GH0ST_ROW_MARKED = 1u << 6, /* picked for an action on many */
};

typedef struct gh0st_row {
    size_t size; /* sizeof(gh0st_row) */
    uint32_t kind;
    uint32_t flags;
    gh0st_str label;
    gh0st_str value;
    gh0st_str icon;     /* a Lucide name, or empty */
    gh0st_str note;     /* a second line, or empty */
    gh0st_str disabled; /* why it can't be used now, or empty */
    uint32_t tone;
    uint32_t level;
} gh0st_row;

void gh0st_ui_list(gh0st_ui *ui, const gh0st_list *list, const gh0st_row *rows, size_t n);

/* An app as home shows it: for gh0st_ui_apps (a list) and gh0st_ui_tiles
 * (a grid). With no icon, `letter` (or the label's first) on a tint. */
typedef struct gh0st_item {
    size_t size; /* sizeof(gh0st_item) */
    gh0st_str label;
    gh0st_str note;
    gh0st_str icon;
    uint32_t letter;
    uint32_t tint; /* one of the palette's tints, by number */
    uint32_t count;
    gh0st_str tag; /* a word on a list row's right, or empty */
    uint32_t tag_tone;
} gh0st_item;

void gh0st_ui_apps(gh0st_ui *ui, const gh0st_list *list, const gh0st_item *items, size_t n);
void gh0st_ui_tiles(gh0st_ui *ui, const gh0st_grid *grid, const gh0st_item *items, size_t n);
void gh0st_ui_field(gh0st_ui *ui, const gh0st_field *field, gh0st_str placeholder, bool focused);
void gh0st_ui_scroll_text(gh0st_ui *ui, const gh0st_scroll *scroll, gh0st_str s);

/* Pixels of the page's own. Take colours and faces from the theme. */
enum {
    GH0ST_COLOR_BG = 0,
    GH0ST_COLOR_SURFACE = 1,
    GH0ST_COLOR_FG = 2,
    GH0ST_COLOR_MUTED = 3,
    GH0ST_COLOR_ACCENT = 4,
    GH0ST_COLOR_ACCENT_FG = 5,
    GH0ST_COLOR_BORDER = 6,
    GH0ST_COLOR_INFO = 7,
    GH0ST_COLOR_OK = 8,
    GH0ST_COLOR_WARNING = 9,
    GH0ST_COLOR_CRITICAL = 10,
    GH0ST_COLOR_SOFT = 11,
    GH0ST_COLOR_DISABLED = 12,
    GH0ST_COLOR_TINT = 16, /* + 0 to 5: the six tints */
};

enum {
    GH0ST_FACE_SMALL = 0,
    GH0ST_FACE_SMALL_BOLD = 1,
    GH0ST_FACE_BODY = 2,
    GH0ST_FACE_BODY_BOLD = 3,
    GH0ST_FACE_TITLE = 4,
    GH0ST_FACE_BIG = 5,
    GH0ST_FACE_MONO = 6,
    GH0ST_FACE_MONO_BOLD = 7,
};

/* The page's rect in screen pixels. */
gh0st_rect gh0st_ui_area(const gh0st_ui *ui);
/* The next h rows of the flow, to draw by hand. */
gh0st_rect gh0st_ui_take(gh0st_ui *ui, int32_t h);
gh0st_color gh0st_ui_color(const gh0st_ui *ui, uint32_t role);
void gh0st_ui_fill(gh0st_ui *ui, gh0st_rect r, gh0st_color c);
void gh0st_ui_round_rect(gh0st_ui *ui, gh0st_rect r, int32_t radius, gh0st_color c);
/* Text on a baseline; returns the x after it. */
int32_t gh0st_ui_draw_text(gh0st_ui *ui, uint32_t face, int32_t x, int32_t baseline, gh0st_str s,
                           gh0st_color c);
int32_t gh0st_ui_measure(const gh0st_ui *ui, uint32_t face, gh0st_str s);
/* RGB565 pixels as they are, clipped: a camera frame. `px` holds
 * stride * (h - 1) + w pixels. */
void gh0st_ui_blit565(gh0st_ui *ui, int32_t x, int32_t y, int32_t w, int32_t h, size_t stride,
                      const uint16_t *px);
/* A spot of the page's own: a pointer press there comes to `pointer`. */
void gh0st_ui_hit(gh0st_ui *ui, gh0st_rect r, uint32_t id);

/* ---- Lists, grids, fields ---------------------------------------------- */

enum {
    GH0ST_ACTION_OTHER = 0,
    GH0ST_ACTION_OPEN = 1,   /* Enter on row index */
    GH0ST_ACTION_CHANGE = 2, /* Left (-1) or Right (+1) on row index */
};

typedef struct gh0st_action {
    uint32_t kind;
    size_t index;
    int32_t delta;
} gh0st_action;

/* `stopping`: Up and Down stop at the ends instead of wrapping. */
gh0st_list *gh0st_list_new(bool stopping);
void gh0st_list_free(gh0st_list *list);
/* Moves the selection; true and *out when the key did an action. */
bool gh0st_list_key(gh0st_list *list, const gh0st_key *key, gh0st_action *out);
size_t gh0st_list_selected(const gh0st_list *list);
void gh0st_list_select(gh0st_list *list, size_t i);
void gh0st_list_set_len(gh0st_list *list, size_t n);

gh0st_grid *gh0st_grid_new(void);
void gh0st_grid_free(gh0st_grid *grid);
/* Moves on the arrows; true and *opened on Enter. */
bool gh0st_grid_key(gh0st_grid *grid, const gh0st_key *key, size_t *opened);
size_t gh0st_grid_selected(const gh0st_grid *grid);
void gh0st_grid_select(gh0st_grid *grid, size_t i);

enum {
    GH0ST_EDIT_NONE = 0,
    GH0ST_EDIT_CHANGED = 1,
    GH0ST_EDIT_SUBMIT = 2, /* Enter */
    GH0ST_EDIT_OTHER = 3, /* A caret key: the text is the same */
};

/* `masked`: dots, for a password. */
gh0st_field *gh0st_field_new(bool masked);
void gh0st_field_free(gh0st_field *field);
uint32_t gh0st_field_key(gh0st_field *field, const gh0st_key *key);
/* Valid until the field changes. */
gh0st_str gh0st_field_text(const gh0st_field *field);
void gh0st_field_set(gh0st_field *field, gh0st_str s);

gh0st_scroll *gh0st_scroll_new(void);
void gh0st_scroll_free(gh0st_scroll *scroll);
/* Up and Down move a line; false for other keys and at the ends. */
bool gh0st_scroll_key(gh0st_scroll *scroll, const gh0st_key *key);
void gh0st_scroll_reset(gh0st_scroll *scroll);

/* ---- The app ----------------------------------------------------------- */

/* Opens a page on top. The library owns `user` from here, even when this
 * fails: then `destroy` runs at once. Returns 0, or GH0ST_ERR_ARG. */
int gh0st_cx_push(gh0st_cx *cx, const gh0st_page_vtable *page, void *user);
/* Closes this page, as Esc would. */
void gh0st_cx_back(gh0st_cx *cx);
/* Closes this page, for a step that is done. */
void gh0st_cx_done(gh0st_cx *cx);
/* Ends the app: every page stops, top first. */
void gh0st_cx_quit(gh0st_cx *cx);
/* Draws again after `ready`, which draws only when asked. */
void gh0st_cx_redraw(gh0st_cx *cx);
void gh0st_cx_toast(gh0st_cx *cx, gh0st_str s);
void gh0st_cx_toast_tone(gh0st_cx *cx, uint32_t tone, gh0st_str s);
/* A toast in the app, or the shell's over whatever is in front. */
void gh0st_cx_notify(gh0st_cx *cx, gh0st_str s);
/* Work the user waits for: after 0.3 s a card, and keys wait. */
void gh0st_cx_busy(gh0st_cx *cx, gh0st_str s);
void gh0st_cx_idle(gh0st_cx *cx);
void gh0st_cx_show_keys(gh0st_cx *cx);
bool gh0st_cx_in_front(const gh0st_cx *cx);
void gh0st_cx_keep_awake(gh0st_cx *cx, bool on);
void gh0st_cx_hold_screen(gh0st_cx *cx, bool hold);

enum {
    GH0ST_DIALOG_CONFIRM = 0,         /* title and line */
    GH0ST_DIALOG_TEXT = 1,            /* one line; placeholder, value */
    GH0ST_DIALOG_PASSWORD = 2,        /* dots, and Alt shows it */
    GH0ST_DIALOG_DEVICE_PASSWORD = 3, /* the user's own password */
};

enum {
    GH0ST_DIALOG_DANGER = 1u << 0,
    GH0ST_DIALOG_HOLD = 1u << 1, /* yes is a red chip on 7, held */
};

typedef struct gh0st_dialog {
    size_t size; /* sizeof(gh0st_dialog) */
    uint32_t kind;
    uint32_t flags;
    gh0st_str title;
    gh0st_str line; /* under the title, or under the field */
    gh0st_str placeholder;
    gh0st_str value;
    gh0st_str yes; /* the words for Enter and Esc */
    gh0st_str no;
    gh0st_str error; /* what was wrong with the last answer */
    gh0st_str also;  /* a second answer that loses data */
} gh0st_dialog;

/* Opens a dialog over the page; `answer` hears how it ended, with id. */
int gh0st_cx_ask(gh0st_cx *cx, uint32_t id, const gh0st_dialog *dialog);
bool gh0st_cx_asking(const gh0st_cx *cx);

/* Timers fire `timer`. Each firing wakes the CPU: keep them for things on
 * screen. A page's timers end when it closes. */
uint64_t gh0st_cx_after(gh0st_cx *cx, uint64_t ms);
uint64_t gh0st_cx_every(gh0st_cx *cx, uint64_t ms);
void gh0st_cx_cancel(gh0st_cx *cx, uint64_t timer);
/* Milliseconds to the next minute of the wall clock. */
uint64_t gh0st_cx_to_next_minute(const gh0st_cx *cx);

/* Runs a program, no shell. Its lines and its end come to `job`. It
 * gets SIGTERM when the page closes. Returns 0 for an empty argv. */
uint64_t gh0st_cx_spawn(gh0st_cx *cx, const gh0st_str *argv, size_t argc);
uint64_t gh0st_cx_spawn_with_input(gh0st_cx *cx, const gh0st_str *argv, size_t argc,
                                   const uint8_t *input, size_t len);

/* Runs a Network tool (docs/kali.md) in Kali with CAP_NET_RAW and
 * CAP_NET_ADMIN only, for an app with X-Gh0st-Permissions=nettools that
 * the user granted it. Its lines and end come to `job`; the SDK asks for
 * the password. A refusal is a line, then exit 210 (password), 211 (no
 * grant), 212 (not listed), 213 (no Kali), 214 (interface in use) or 215.
 * `_on` readies Wi-Fi interface `iface` first, in monitor mode if asked.
 * Returns 0 for an empty argv. */
uint64_t gh0st_cx_net_tool(gh0st_cx *cx, const gh0st_str *argv, size_t argc);
uint64_t gh0st_cx_net_tool_on(gh0st_cx *cx, gh0st_str iface, bool monitor,
                              const gh0st_str *argv, size_t argc);
/* ~/.local/share/net-tools/<app>: where a Network tool runs and writes. */
gh0st_str gh0st_cx_net_tool_folder(gh0st_cx *cx);

/* An fd of the app's own in the loop: `ready` when it is readable. */
uint64_t gh0st_cx_watch(gh0st_cx *cx, int fd);
void gh0st_cx_unwatch(gh0st_cx *cx, uint64_t watch);
void gh0st_cx_write(gh0st_cx *cx, uint64_t watch, const uint8_t *bytes, size_t len);

/* The shared settings, ~/.config/cardputerzero/config.json. Start keys
 * with the app's name and a dot. */
bool gh0st_cx_get_str(gh0st_cx *cx, gh0st_str key, gh0st_str *out);
bool gh0st_cx_get_int(gh0st_cx *cx, gh0st_str key, int64_t *out);
bool gh0st_cx_get_bool(gh0st_cx *cx, gh0st_str key, bool *out);
void gh0st_cx_set_str(gh0st_cx *cx, gh0st_str key, gh0st_str value);
void gh0st_cx_set_int(gh0st_cx *cx, gh0st_str key, int64_t value);
void gh0st_cx_set_bool(gh0st_cx *cx, gh0st_str key, bool value);
void gh0st_cx_remove(gh0st_cx *cx, gh0st_str key);
/* ~/.local/share/<app>, for the app's own files. */
gh0st_str gh0st_cx_data_dir(gh0st_cx *cx);

/* A notice that waits in the shell's list; the same tag replaces it. */
void gh0st_cx_post(gh0st_cx *cx, gh0st_str tag, gh0st_str title, gh0st_str body);
void gh0st_cx_unpost(gh0st_cx *cx, gh0st_str tag);
/* Another app, by its desktop file stem or program. */
void gh0st_cx_open(gh0st_cx *cx, gh0st_str name);
void gh0st_cx_open_file(gh0st_cx *cx, gh0st_str path);
bool gh0st_cx_copy(gh0st_cx *cx, const uint8_t *bytes, size_t len);
bool gh0st_cx_paste(gh0st_cx *cx, gh0st_str *out);

enum {
    GH0ST_SOUND_MOVE = 0,
    GH0ST_SOUND_SELECT = 1,
    GH0ST_SOUND_BACK = 2,
    GH0ST_SOUND_OPEN = 3,
    GH0ST_SOUND_CLOSE = 4,
    GH0ST_SOUND_LOCK = 5,
    GH0ST_SOUND_UNLOCK = 6,
    GH0ST_SOUND_ERROR = 7,
    GH0ST_SOUND_NOTICE = 8,
    GH0ST_SOUND_WARN = 9,
    GH0ST_SOUND_BOOT = 10,
    GH0ST_SOUND_SHUTTER = 11,
};

void gh0st_cx_sound(gh0st_cx *cx, uint32_t sound);

#ifdef __cplusplus
}
#endif

#endif /* GH0ST_APP_H */
