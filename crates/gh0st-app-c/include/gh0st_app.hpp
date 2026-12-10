// gh0st_app.hpp: SDK v1 for C++17, header only, over gh0st_app.h.
//
// An app is a stack of pages. Derive from gh0st::Page, override title()
// and draw(), and hand the first page to gh0st::run. docs/sdk-c.md is the
// guide.
//
//   struct Hello : gh0st::Page {
//       std::string_view title() const override { return "Hello"; }
//       void draw(gh0st::Ui &ui) const override { ui.heading("Hello"); }
//   };
//   int main(int argc, char **argv) {
//       return gh0st::run(std::make_unique<Hello>(), argc, argv);
//   }
//
// Text goes in as std::string_view and is copied where it is kept. Text
// that comes out (an answer, a job's line) is a view valid during the
// call: copy it to keep it. An exception that leaves a hook ends the app
// as SIGTERM would, and gh0st::run throws it again once every page has
// stopped. It never crosses into the library.
#ifndef GH0ST_APP_HPP
#define GH0ST_APP_HPP

#include "gh0st_app.h"

#include <cstdint>
#include <exception>
#include <functional>
#include <initializer_list>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

namespace gh0st {

inline gh0st_str str(std::string_view s) { return gh0st_str{s.data(), s.size()}; }
inline std::string_view view(gh0st_str s) {
    return s.ptr ? std::string_view(s.ptr, s.len) : std::string_view();
}

enum class Tone : uint32_t {
    Info = GH0ST_TONE_INFO,
    Ok = GH0ST_TONE_OK,
    Warning = GH0ST_TONE_WARNING,
    Critical = GH0ST_TONE_CRITICAL,
};

enum class Sound : uint32_t {
    Move = GH0ST_SOUND_MOVE,
    Select = GH0ST_SOUND_SELECT,
    Back = GH0ST_SOUND_BACK,
    Open = GH0ST_SOUND_OPEN,
    Close = GH0ST_SOUND_CLOSE,
    Lock = GH0ST_SOUND_LOCK,
    Unlock = GH0ST_SOUND_UNLOCK,
    Error = GH0ST_SOUND_ERROR,
    Notice = GH0ST_SOUND_NOTICE,
    Warn = GH0ST_SOUND_WARN,
    Boot = GH0ST_SOUND_BOOT,
    Shutter = GH0ST_SOUND_SHUTTER,
};

// A key press, as the page sees it once the layers are applied.
class Key {
public:
    enum Kind : uint32_t {
        None = GH0ST_KEY_NONE,
        Up = GH0ST_KEY_UP,
        Down = GH0ST_KEY_DOWN,
        Left = GH0ST_KEY_LEFT,
        Right = GH0ST_KEY_RIGHT,
        Enter = GH0ST_KEY_ENTER,
        Back = GH0ST_KEY_BACK,
        Tab = GH0ST_KEY_TAB,
        Backspace = GH0ST_KEY_BACKSPACE,
        Delete = GH0ST_KEY_DELETE,
        Soft = GH0ST_KEY_SOFT,
        Char = GH0ST_KEY_CHAR,
        Ctrl = GH0ST_KEY_CTRL,
        Alt = GH0ST_KEY_ALT,
        Other = GH0ST_KEY_OTHER,
    };

    explicit Key(gh0st_key k) : k_(k) {}
    Kind kind() const { return static_cast<Kind>(k_.kind); }
    uint32_t code() const { return k_.code; }
    bool operator==(Kind k) const { return k_.kind == k; }
    bool operator!=(Kind k) const { return k_.kind != k; }
    // The number key 5 to 7 under a chip.
    bool soft(uint32_t n) const { return k_.kind == Soft && k_.code == n; }
    // A typed character.
    bool is_char(char32_t c) const { return k_.kind == Char && k_.code == c; }
    bool ctrl(char32_t c) const { return k_.kind == Ctrl && k_.code == c; }
    const gh0st_key *raw() const { return &k_; }

private:
    gh0st_key k_;
};

// How a command was used.
struct Step {
    enum Kind : uint32_t {
        Other = GH0ST_STEP_OTHER,
        Run = GH0ST_STEP_RUN,
        Prev = GH0ST_STEP_PREV,
        Next = GH0ST_STEP_NEXT,
        Nth = GH0ST_STEP_NTH,
    };
    Kind kind;
    uint32_t n;
};

// How a dialog ended. `text` is the field's, valid during the call.
struct Answer {
    enum Kind : uint32_t {
        Other = GH0ST_ANSWER_OTHER,
        Yes = GH0ST_ANSWER_YES,
        No = GH0ST_ANSWER_NO,
        Also = GH0ST_ANSWER_ALSO,
    };
    Kind kind;
    std::string_view text;
    bool yes() const { return kind == Yes; }
};

// What a job did. `line` is valid during the call.
struct JobEvent {
    enum Kind : uint32_t {
        Other = GH0ST_JOB_OTHER,
        Line = GH0ST_JOB_LINE,
        Done = GH0ST_JOB_DONE,
    };
    Kind kind;
    std::string_view line;
    // The exit code; none when a signal ended it or it couldn't start.
    std::optional<int> code;
};

struct Pointer {
    enum Kind : uint32_t {
        Other = GH0ST_POINTER_OTHER,
        Press = GH0ST_POINTER_PRESS,
        Release = GH0ST_POINTER_RELEASE,
        Move = GH0ST_POINTER_MOVE,
        Wheel = GH0ST_POINTER_WHEEL,
        Cancel = GH0ST_POINTER_CANCEL,
    };
    explicit Pointer(const gh0st_pointer &p) : raw(p) {}
    Kind kind() const { return static_cast<Kind>(raw.kind); }
    // The page's own spot under it, from Ui::hit.
    std::optional<uint32_t> spot() const {
        return raw.has_raw ? std::optional<uint32_t>(raw.raw) : std::nullopt;
    }
    gh0st_pointer raw;
};

struct Status {
    std::string_view word;
    Tone tone = Tone::Info;
};

// What a list key did.
struct Action {
    enum Kind : uint32_t {
        Other = GH0ST_ACTION_OTHER,
        Open = GH0ST_ACTION_OPEN,
        Change = GH0ST_ACTION_CHANGE,
    };
    Kind kind;
    size_t index;
    int delta;
};

// ---- Widget state, owned by the page ----------------------------------

// A list's selection and scroll. Keep one in the page; draw it with
// Ui::list.
class List {
public:
    explicit List(bool stopping = false) : l_(gh0st_list_new(stopping)) {}
    ~List() { gh0st_list_free(l_); }
    List(const List &) = delete;
    List &operator=(const List &) = delete;
    List(List &&o) noexcept : l_(std::exchange(o.l_, nullptr)) {}
    List &operator=(List &&o) noexcept {
        std::swap(l_, o.l_);
        return *this;
    }

    // Up and Down move; Enter opens, Left and Right change.
    std::optional<Action> key(const Key &k) {
        gh0st_action a{};
        if (!gh0st_list_key(l_, k.raw(), &a)) return std::nullopt;
        return Action{static_cast<Action::Kind>(a.kind), a.index, a.delta};
    }
    size_t selected() const { return gh0st_list_selected(l_); }
    void select(size_t i) { gh0st_list_select(l_, i); }
    void set_len(size_t n) { gh0st_list_set_len(l_, n); }
    const gh0st_list *raw() const { return l_; }

private:
    gh0st_list *l_;
};

// A grid's selection, for Ui::tiles.
class Grid {
public:
    Grid() : g_(gh0st_grid_new()) {}
    ~Grid() { gh0st_grid_free(g_); }
    Grid(const Grid &) = delete;
    Grid &operator=(const Grid &) = delete;
    Grid(Grid &&o) noexcept : g_(std::exchange(o.g_, nullptr)) {}
    Grid &operator=(Grid &&o) noexcept {
        std::swap(g_, o.g_);
        return *this;
    }

    // The arrows move; the tile Enter opened.
    std::optional<size_t> key(const Key &k) {
        size_t i = 0;
        if (!gh0st_grid_key(g_, k.raw(), &i)) return std::nullopt;
        return i;
    }
    size_t selected() const { return gh0st_grid_selected(g_); }
    void select(size_t i) { gh0st_grid_select(g_, i); }
    const gh0st_grid *raw() const { return g_; }

private:
    gh0st_grid *g_;
};

enum class Edit : uint32_t {
    None = GH0ST_EDIT_NONE,
    Changed = GH0ST_EDIT_CHANGED,
    Submit = GH0ST_EDIT_SUBMIT,
    Other = GH0ST_EDIT_OTHER, // a caret key: the text is the same
};

// A line of text the user types. While it has focus, typing() is true.
class Field {
public:
    explicit Field(bool masked = false) : f_(gh0st_field_new(masked)) {}
    ~Field() { gh0st_field_free(f_); }
    Field(const Field &) = delete;
    Field &operator=(const Field &) = delete;
    Field(Field &&o) noexcept : f_(std::exchange(o.f_, nullptr)) {}
    Field &operator=(Field &&o) noexcept {
        std::swap(f_, o.f_);
        return *this;
    }

    Edit key(const Key &k) { return static_cast<Edit>(gh0st_field_key(f_, k.raw())); }
    // Valid until the field changes.
    std::string_view text() const { return view(gh0st_field_text(f_)); }
    void set(std::string_view s) { gh0st_field_set(f_, str(s)); }
    const gh0st_field *raw() const { return f_; }

private:
    gh0st_field *f_;
};

// Where a long text is scrolled to, for Ui::scroll_text.
class Scroll {
public:
    Scroll() : s_(gh0st_scroll_new()) {}
    ~Scroll() { gh0st_scroll_free(s_); }
    Scroll(const Scroll &) = delete;
    Scroll &operator=(const Scroll &) = delete;
    Scroll(Scroll &&o) noexcept : s_(std::exchange(o.s_, nullptr)) {}
    Scroll &operator=(Scroll &&o) noexcept {
        std::swap(s_, o.s_);
        return *this;
    }

    bool key(const Key &k) { return gh0st_scroll_key(s_, k.raw()); }
    void reset() { gh0st_scroll_reset(s_); }
    const gh0st_scroll *raw() const { return s_; }

private:
    gh0st_scroll *s_;
};

// ---- Drawing ----------------------------------------------------------

// One row of a list. It points at its strings: keep them alive until the
// Ui::list call that draws it returns.
struct Row {
    gh0st_row r{};

    static Row text(std::string_view label) { return make(GH0ST_ROW_TEXT, label); }
    static Row link(std::string_view label) { return make(GH0ST_ROW_LINK, label); }
    static Row info(std::string_view label, std::string_view value) {
        return make(GH0ST_ROW_INFO, label).value(value);
    }
    static Row toggle(std::string_view label, bool on) {
        return make(GH0ST_ROW_TOGGLE, label).flag(GH0ST_ROW_ON, on);
    }
    static Row choice(std::string_view label, std::string_view value) {
        return make(GH0ST_ROW_CHOICE, label).value(value);
    }
    static Row level(std::string_view label, uint32_t percent) {
        Row r = make(GH0ST_ROW_LEVEL, label);
        r.r.level = percent;
        return r;
    }
    static Row pick(std::string_view label, bool picked) {
        return make(GH0ST_ROW_PICK, label).flag(GH0ST_ROW_ON, picked);
    }
    static Row tag(std::string_view label, std::string_view word, Tone tone) {
        Row r = make(GH0ST_ROW_TAG, label).value(word);
        r.r.tone = static_cast<uint32_t>(tone);
        return r;
    }
    static Row signal(std::string_view label, uint32_t bars, bool secure) {
        Row r = make(GH0ST_ROW_SIGNAL, label).flag(GH0ST_ROW_ON, secure);
        r.r.level = bars;
        return r;
    }

    Row &value(std::string_view v) {
        r.value = str(v);
        return *this;
    }
    Row &icon(std::string_view name) {
        r.icon = str(name);
        return *this;
    }
    Row &note(std::string_view n) {
        r.note = str(n);
        return *this;
    }
    Row &disabled(std::string_view why) {
        r.disabled = str(why);
        return *this;
    }
    Row &dim() { return flag(GH0ST_ROW_DIM, true); }
    Row &plain() { return flag(GH0ST_ROW_PLAIN, true); }
    Row &blank() { return flag(GH0ST_ROW_BLANK, true); }
    Row &danger() { return flag(GH0ST_ROW_DANGER, true); }
    Row &armed(bool on) { return flag(GH0ST_ROW_ARMED, on); }
    Row &marked(bool on) { return flag(GH0ST_ROW_MARKED, on); }

private:
    static Row make(uint32_t kind, std::string_view label) {
        Row r;
        r.r.size = sizeof(gh0st_row);
        r.r.kind = kind;
        r.r.label = str(label);
        return r;
    }
    Row &flag(uint32_t f, bool on) {
        r.flags = on ? (r.flags | f) : (r.flags & ~f);
        return *this;
    }
};

// An app as home shows it, for Ui::apps and Ui::tiles. It points at its
// strings, as Row does.
struct Item {
    gh0st_item i{};

    explicit Item(std::string_view label) {
        i.size = sizeof(gh0st_item);
        i.label = str(label);
    }
    Item &note(std::string_view n) {
        i.note = str(n);
        return *this;
    }
    Item &icon(std::string_view name) {
        i.icon = str(name);
        return *this;
    }
    Item &letter(char32_t c) {
        i.letter = c;
        return *this;
    }
    Item &tint(uint32_t n) {
        i.tint = n;
        return *this;
    }
    Item &count(uint32_t n) {
        i.count = n;
        return *this;
    }
    Item &tag(std::string_view word, Tone tone) {
        i.tag = str(word);
        i.tag_tone = static_cast<uint32_t>(tone);
        return *this;
    }
};

// A key and what it does, for Ui::keys and Ui::notice.
struct KeyHint {
    gh0st_key_hint k{};

    KeyHint(std::string_view key, std::string_view label) {
        k.size = sizeof(gh0st_key_hint);
        k.key = str(key);
        k.label = str(label);
    }
    // A pointer press runs command `id`.
    KeyHint &runs(uint32_t id) {
        k.runs = true;
        k.command = id;
        return *this;
    }
};

using Rect = gh0st_rect;
using Color = gh0st_color;

enum class Role : uint32_t {
    Bg = GH0ST_COLOR_BG,
    Surface = GH0ST_COLOR_SURFACE,
    Fg = GH0ST_COLOR_FG,
    Muted = GH0ST_COLOR_MUTED,
    Accent = GH0ST_COLOR_ACCENT,
    AccentFg = GH0ST_COLOR_ACCENT_FG,
    Border = GH0ST_COLOR_BORDER,
    Info = GH0ST_COLOR_INFO,
    Ok = GH0ST_COLOR_OK,
    Warning = GH0ST_COLOR_WARNING,
    Critical = GH0ST_COLOR_CRITICAL,
    Soft = GH0ST_COLOR_SOFT,
    Disabled = GH0ST_COLOR_DISABLED,
};

enum class Face : uint32_t {
    Small = GH0ST_FACE_SMALL,
    SmallBold = GH0ST_FACE_SMALL_BOLD,
    Body = GH0ST_FACE_BODY,
    BodyBold = GH0ST_FACE_BODY_BOLD,
    Title = GH0ST_FACE_TITLE,
    Big = GH0ST_FACE_BIG,
    Mono = GH0ST_FACE_MONO,
    MonoBold = GH0ST_FACE_MONO_BOLD,
};

// What draw() draws with. Each call stacks below the last.
class Ui {
public:
    explicit Ui(gh0st_ui *u) : u_(u) {}

    void heading(std::string_view s) { gh0st_ui_heading(u_, str(s)); }
    void text(std::string_view s) { gh0st_ui_text(u_, str(s)); }
    void note(std::string_view s) { gh0st_ui_note(u_, str(s)); }
    void section(std::string_view s) { gh0st_ui_section(u_, str(s)); }
    void readout(std::string_view label, std::string_view value) {
        gh0st_ui_readout(u_, str(label), str(value));
    }
    void big(std::string_view s) { gh0st_ui_big(u_, str(s)); }
    void message(std::string_view icon, std::string_view s) {
        gh0st_ui_message(u_, str(icon), str(s));
    }
    void space(int32_t px) { gh0st_ui_space(u_, px); }
    // 0 to 100; none moves a segment at `phase` while the end isn't known.
    void progress(std::string_view label, std::optional<int> percent, uint8_t phase = 0) {
        gh0st_ui_progress(u_, str(label), percent.value_or(-1), phase);
    }
    void keys(const std::vector<KeyHint> &keys) {
        std::vector<gh0st_key_hint> raw;
        raw.reserve(keys.size());
        for (const auto &k : keys) raw.push_back(k.k);
        gh0st_ui_keys(u_, raw.data(), raw.size());
    }
    void notice(std::string_view icon, std::optional<Tone> tone, std::string_view text,
                std::string_view note, const std::vector<KeyHint> &keys = {}) {
        std::vector<gh0st_key_hint> raw;
        for (const auto &k : keys) raw.push_back(k.k);
        gh0st_ui_notice(u_, str(icon), tone ? static_cast<int32_t>(*tone) : -1, str(text),
                        str(note), raw.data(), raw.size());
    }
    void list(const List &l, const std::vector<Row> &rows) {
        std::vector<gh0st_row> raw;
        raw.reserve(rows.size());
        for (const auto &r : rows) raw.push_back(r.r);
        gh0st_ui_list(u_, l.raw(), raw.data(), raw.size());
    }
    void apps(const List &l, const std::vector<Item> &items) {
        auto raw = items_of(items);
        gh0st_ui_apps(u_, l.raw(), raw.data(), raw.size());
    }
    void tiles(const Grid &g, const std::vector<Item> &items) {
        auto raw = items_of(items);
        gh0st_ui_tiles(u_, g.raw(), raw.data(), raw.size());
    }
    void field(const Field &f, std::string_view placeholder, bool focused) {
        gh0st_ui_field(u_, f.raw(), str(placeholder), focused);
    }
    void scroll_text(const Scroll &s, std::string_view text) {
        gh0st_ui_scroll_text(u_, s.raw(), str(text));
    }

    Rect area() const { return gh0st_ui_area(u_); }
    Rect take(int32_t rows) { return gh0st_ui_take(u_, rows); }
    Color color(Role r) const { return gh0st_ui_color(u_, static_cast<uint32_t>(r)); }
    // One of the palette's six tints.
    Color tint(uint32_t n) const { return gh0st_ui_color(u_, GH0ST_COLOR_TINT + n % 6); }
    void fill(Rect r, Color c) { gh0st_ui_fill(u_, r, c); }
    void round_rect(Rect r, int32_t radius, Color c) { gh0st_ui_round_rect(u_, r, radius, c); }
    int32_t draw_text(Face f, int32_t x, int32_t baseline, std::string_view s, Color c) {
        return gh0st_ui_draw_text(u_, static_cast<uint32_t>(f), x, baseline, str(s), c);
    }
    int32_t measure(Face f, std::string_view s) const {
        return gh0st_ui_measure(u_, static_cast<uint32_t>(f), str(s));
    }
    void blit565(int32_t x, int32_t y, int32_t w, int32_t h, size_t stride, const uint16_t *px) {
        gh0st_ui_blit565(u_, x, y, w, h, stride, px);
    }
    void hit(Rect r, uint32_t id) { gh0st_ui_hit(u_, r, id); }
    gh0st_ui *raw() const { return u_; }

private:
    static std::vector<gh0st_item> items_of(const std::vector<Item> &items) {
        std::vector<gh0st_item> raw;
        raw.reserve(items.size());
        for (const auto &i : items) raw.push_back(i.i);
        return raw;
    }
    gh0st_ui *u_;
};

// ---- Bars and commands ------------------------------------------------

namespace chip {
constexpr uint32_t danger = GH0ST_CHIP_DANGER;
constexpr uint32_t hold = GH0ST_CHIP_HOLD;
constexpr uint32_t armed = GH0ST_CHIP_ARMED;
constexpr uint32_t main = GH0ST_CHIP_MAIN;
constexpr uint32_t on = GH0ST_CHIP_ON;
constexpr uint32_t disabled = GH0ST_CHIP_DISABLED;
constexpr uint32_t busy = GH0ST_CHIP_BUSY;
} // namespace chip

// The OS bars a page asks for, in bars(). The default is the top bar and
// the action bar, with the menu on 8.
class Bars {
public:
    enum Kind : uint32_t {
        Top = GH0ST_BARS_TOP,
        TopOnly = GH0ST_BARS_TOP_ONLY,
        Actions = GH0ST_BARS_ACTIONS,
        None = GH0ST_BARS_NONE,
        Full = GH0ST_BARS_FULL,
    };
    explicit Bars(gh0st_bars *b) : b_(b) {}
    Bars &set(Kind k) {
        gh0st_bars_set(b_, k);
        return *this;
    }
    Bars &over() {
        gh0st_bars_over(b_);
        return *this;
    }
    Bars &no_menu() {
        gh0st_bars_no_menu(b_);
        return *this;
    }
    // A chip over key 4 to 7; its key comes to key() as Key::Soft.
    Bars &chip(uint8_t key, std::string_view icon, std::string_view word, uint32_t flags = 0) {
        gh0st_bars_chip(b_, key, str(icon), str(word), flags);
        return *this;
    }
    // A chip that runs command `id`.
    Bars &chip_runs(uint8_t key, std::string_view icon, std::string_view word, uint32_t id,
                    uint32_t flags = 0) {
        gh0st_bars_chip_runs(b_, key, str(icon), str(word), id, flags);
        return *this;
    }
    // A key hint shown while the page types.
    Bars &hint(std::string_view key, std::string_view label) {
        gh0st_bars_hint(b_, str(key), str(label));
        return *this;
    }

private:
    gh0st_bars *b_;
};

// The page's commands, in commands(): menu rows, keys, Help and chips.
// Add one, then chain what shapes it.
class Commands {
public:
    explicit Commands(gh0st_commands *c) : c_(c) {}
    Commands &group(std::string_view name) {
        gh0st_commands_group(c_, str(name));
        return *this;
    }
    Commands &action(uint32_t id, std::string_view label) {
        gh0st_commands_action(c_, id, str(label));
        return *this;
    }
    Commands &toggle(uint32_t id, std::string_view label, bool on) {
        gh0st_commands_toggle(c_, id, str(label), on);
        return *this;
    }
    Commands &choice(uint32_t id, std::string_view label, std::string_view value) {
        gh0st_commands_choice(c_, id, str(label), str(value));
        return *this;
    }
    Commands &keys(std::string_view spec) {
        gh0st_commands_keys(c_, str(spec));
        return *this;
    }
    Commands &chip(uint8_t key, std::string_view icon, std::string_view word) {
        gh0st_commands_chip(c_, key, str(icon), str(word));
        return *this;
    }
    Commands &hint(std::string_view word) {
        gh0st_commands_hint(c_, str(word));
        return *this;
    }
    Commands &mode(std::string_view name, bool on) {
        gh0st_commands_mode(c_, str(name), on);
        return *this;
    }
    Commands &keys_only() {
        gh0st_commands_keys_only(c_);
        return *this;
    }
    Commands &repeats() {
        gh0st_commands_repeats(c_);
        return *this;
    }
    Commands &confirm() {
        gh0st_commands_confirm(c_);
        return *this;
    }
    Commands &closes() {
        gh0st_commands_closes(c_);
        return *this;
    }
    Commands &opens() {
        gh0st_commands_opens(c_);
        return *this;
    }
    Commands &enabled(bool on) {
        gh0st_commands_enabled(c_, on);
        return *this;
    }

private:
    gh0st_commands *c_;
};

// A question over the page, for Cx::ask. It points at its strings until
// ask returns.
struct Dialog {
    gh0st_dialog d{};

    static Dialog confirm(std::string_view title, std::string_view line) {
        Dialog x = make(GH0ST_DIALOG_CONFIRM, title);
        x.d.line = str(line);
        return x;
    }
    static Dialog text(std::string_view title, std::string_view placeholder) {
        Dialog x = make(GH0ST_DIALOG_TEXT, title);
        x.d.placeholder = str(placeholder);
        return x;
    }
    static Dialog password(std::string_view title) { return make(GH0ST_DIALOG_PASSWORD, title); }
    static Dialog device_password() { return make(GH0ST_DIALOG_DEVICE_PASSWORD, {}); }

    Dialog &value(std::string_view s) {
        d.value = str(s);
        return *this;
    }
    Dialog &line(std::string_view s) {
        d.line = str(s);
        return *this;
    }
    Dialog &yes(std::string_view s) {
        d.yes = str(s);
        return *this;
    }
    Dialog &no(std::string_view s) {
        d.no = str(s);
        return *this;
    }
    Dialog &error(std::string_view s) {
        d.error = str(s);
        return *this;
    }
    Dialog &also(std::string_view s) {
        d.also = str(s);
        return *this;
    }
    Dialog &danger() {
        d.flags |= GH0ST_DIALOG_DANGER;
        return *this;
    }
    Dialog &hold() {
        d.flags |= GH0ST_DIALOG_DANGER | GH0ST_DIALOG_HOLD;
        return *this;
    }

private:
    static Dialog make(uint32_t kind, std::string_view title) {
        Dialog x;
        x.d.size = sizeof(gh0st_dialog);
        x.d.kind = kind;
        x.d.title = str(title);
        return x;
    }
};

class Page;
class Cx;

namespace detail {
struct Hooks;
inline std::exception_ptr &failure() {
    static std::exception_ptr e;
    return e;
}
} // namespace detail

// The app, during an event: what a page asks for.
class Cx {
public:
    Cx(gh0st_cx *c, Page *page) : c_(c), page_(page) {}

    // Opens a page on top. It starts once this hook returns.
    void push(std::unique_ptr<Page> page);
    void back() { gh0st_cx_back(c_); }
    void done() { gh0st_cx_done(c_); }
    void quit() { gh0st_cx_quit(c_); }
    void redraw() { gh0st_cx_redraw(c_); }
    void toast(std::string_view s) { gh0st_cx_toast(c_, str(s)); }
    void toast(Tone t, std::string_view s) {
        gh0st_cx_toast_tone(c_, static_cast<uint32_t>(t), str(s));
    }
    void notify(std::string_view s) { gh0st_cx_notify(c_, str(s)); }
    void busy(std::string_view s) { gh0st_cx_busy(c_, str(s)); }
    void idle() { gh0st_cx_idle(c_); }
    void show_keys() { gh0st_cx_show_keys(c_); }
    bool in_front() const { return gh0st_cx_in_front(c_); }
    void keep_awake(bool on) { gh0st_cx_keep_awake(c_, on); }
    void hold_screen(bool hold) { gh0st_cx_hold_screen(c_, hold); }
    void sound(Sound s) { gh0st_cx_sound(c_, static_cast<uint32_t>(s)); }

    // A dialog whose answer comes to Page::answer with `id`.
    void ask(uint32_t id, const Dialog &d) { gh0st_cx_ask(c_, id, &d.d); }
    // A dialog whose answer comes to `then`.
    void ask(const Dialog &d, std::function<void(Cx &, const Answer &)> then);
    bool asking() const { return gh0st_cx_asking(c_); }

    // Timers. Without a function they come to Page::timer.
    uint64_t after(uint64_t ms) { return gh0st_cx_after(c_, ms); }
    uint64_t after(uint64_t ms, std::function<void(Cx &)> fn);
    uint64_t every(uint64_t ms) { return gh0st_cx_every(c_, ms); }
    uint64_t every(uint64_t ms, std::function<void(Cx &)> fn);
    void cancel(uint64_t timer);
    uint64_t to_next_minute() const { return gh0st_cx_to_next_minute(c_); }

    // A program, no shell. Without a function its lines and end come to
    // Page::job.
    uint64_t spawn(std::initializer_list<std::string_view> argv) {
        return spawn(std::vector<std::string_view>(argv));
    }
    uint64_t spawn(const std::vector<std::string_view> &argv) {
        auto raw = args(argv);
        return gh0st_cx_spawn(c_, raw.data(), raw.size());
    }
    uint64_t spawn(const std::vector<std::string_view> &argv,
                   std::function<void(Cx &, const JobEvent &)> fn);
    uint64_t spawn_with_input(const std::vector<std::string_view> &argv, std::string_view input) {
        auto raw = args(argv);
        return gh0st_cx_spawn_with_input(c_, raw.data(), raw.size(),
                                         reinterpret_cast<const uint8_t *>(input.data()),
                                         input.size());
    }

    // A Network tool, in Kali with the two network caps. Lines and end
    // come to Page::job, or to `fn`; the SDK asks for the password.
    uint64_t net_tool(std::initializer_list<std::string_view> argv) {
        return net_tool(std::vector<std::string_view>(argv));
    }
    uint64_t net_tool(const std::vector<std::string_view> &argv) {
        auto raw = args(argv);
        return gh0st_cx_net_tool(c_, raw.data(), raw.size());
    }
    uint64_t net_tool(const std::vector<std::string_view> &argv,
                      std::function<void(Cx &, const JobEvent &)> fn);
    uint64_t net_tool_on(std::string_view iface, bool monitor,
                         const std::vector<std::string_view> &argv) {
        auto raw = args(argv);
        return gh0st_cx_net_tool_on(c_, str(iface), monitor, raw.data(), raw.size());
    }
    std::string net_tool_folder() { return std::string(view(gh0st_cx_net_tool_folder(c_))); }

    // An fd of the page's own: Page::ready when it is readable.
    uint64_t watch(int fd) { return gh0st_cx_watch(c_, fd); }
    void unwatch(uint64_t w) { gh0st_cx_unwatch(c_, w); }
    void write(uint64_t w, std::string_view bytes) {
        gh0st_cx_write(c_, w, reinterpret_cast<const uint8_t *>(bytes.data()), bytes.size());
    }

    // The shared settings. Start keys with the app's name and a dot.
    std::optional<std::string> get_str(std::string_view key) {
        gh0st_str v{};
        if (!gh0st_cx_get_str(c_, str(key), &v)) return std::nullopt;
        return std::string(view(v));
    }
    std::optional<int64_t> get_int(std::string_view key) {
        int64_t v = 0;
        if (!gh0st_cx_get_int(c_, str(key), &v)) return std::nullopt;
        return v;
    }
    std::optional<bool> get_bool(std::string_view key) {
        bool v = false;
        if (!gh0st_cx_get_bool(c_, str(key), &v)) return std::nullopt;
        return v;
    }
    void set_str(std::string_view key, std::string_view v) {
        gh0st_cx_set_str(c_, str(key), str(v));
    }
    void set_int(std::string_view key, int64_t v) { gh0st_cx_set_int(c_, str(key), v); }
    void set_bool(std::string_view key, bool v) { gh0st_cx_set_bool(c_, str(key), v); }
    void remove(std::string_view key) { gh0st_cx_remove(c_, str(key)); }
    std::string data_dir() { return std::string(view(gh0st_cx_data_dir(c_))); }

    void post(std::string_view tag, std::string_view title, std::string_view body) {
        gh0st_cx_post(c_, str(tag), str(title), str(body));
    }
    void unpost(std::string_view tag) { gh0st_cx_unpost(c_, str(tag)); }
    void open(std::string_view app) { gh0st_cx_open(c_, str(app)); }
    void open_file(std::string_view path) { gh0st_cx_open_file(c_, str(path)); }
    bool copy(std::string_view bytes) {
        return gh0st_cx_copy(c_, reinterpret_cast<const uint8_t *>(bytes.data()), bytes.size());
    }
    std::optional<std::string> paste() {
        gh0st_str v{};
        if (!gh0st_cx_paste(c_, &v)) return std::nullopt;
        return std::string(view(v));
    }

    gh0st_cx *raw() const { return c_; }

private:
    static std::vector<gh0st_str> args(const std::vector<std::string_view> &argv) {
        std::vector<gh0st_str> raw;
        raw.reserve(argv.size());
        for (auto a : argv) raw.push_back(str(a));
        return raw;
    }
    gh0st_cx *c_;
    Page *page_;
};

// A page. Override title() and draw(); the other hooks have defaults.
// docs/lifecycle.md has the order the hooks come in.
class Page {
public:
    virtual ~Page() = default;

    virtual std::string_view title() const = 0;
    // Draws in what the bars leave. It runs for every frame: change no
    // state here.
    virtual void draw(Ui &ui) const = 0;
    virtual std::string_view icon() const { return {}; }
    virtual std::optional<std::string_view> context() const { return std::nullopt; }
    virtual std::string_view about() const { return {}; }
    virtual std::optional<Status> status() const { return std::nullopt; }
    virtual void bars(Bars &) const {}
    virtual void commands(Commands &) const {}
    virtual bool typing() const { return false; }

    virtual void start(Cx &) {}
    virtual void stop(Cx &) {}
    virtual void covered(Cx &) {}
    virtual void uncovered(Cx &) {}
    virtual void front(bool, Cx &) {}
    virtual void key(const Key &, Cx &) {}
    // Esc or 4. Return false to stay.
    virtual bool back(Cx &) { return true; }
    virtual void command(uint32_t, const Step &, Cx &) {}
    virtual void answer(uint32_t, const Answer &, Cx &) {}
    virtual void timer(uint64_t, Cx &) {}
    virtual void job(uint64_t, const JobEvent &, Cx &) {}
    virtual void ready(uint64_t, Cx &) {}
    virtual void opened(const std::vector<std::string_view> &, Cx &) {}
    virtual void network_changed(Cx &) {}
    virtual void low_memory(uint8_t, Cx &) {}
    virtual void locked(bool, Cx &) {}
    // Return true to take the event.
    virtual bool pointer(const Pointer &, Cx &) { return false; }

private:
    friend class Cx;
    friend struct detail::Hooks;
    struct Timer {
        std::function<void(Cx &)> fn;
        bool once;
    };
    std::unordered_map<uint64_t, Timer> timers_;
    std::unordered_map<uint64_t, std::function<void(Cx &, const JobEvent &)>> jobs_;
    std::unordered_map<uint32_t, std::function<void(Cx &, const Answer &)>> answers_;
    uint32_t next_answer_ = 0;
};

namespace detail {

// Every hook runs its body here: an exception ends the app, never
// reaching the library.
template <typename F> void guard(F &&f) noexcept {
    try {
        f();
    } catch (...) {
        if (!failure()) failure() = std::current_exception();
        gh0st_quit();
    }
}

template <typename R, typename F> R guard_or(R fallback, F &&f) noexcept {
    try {
        return f();
    } catch (...) {
        if (!failure()) failure() = std::current_exception();
        gh0st_quit();
        return fallback;
    }
}

struct Hooks {
    static Page *p(void *u) { return static_cast<Page *>(u); }

    static void destroy(void *u) { delete p(u); }
    static void title(void *u, gh0st_text *out) {
        guard([&] { gh0st_text_set(out, str(p(u)->title())); });
    }
    static void draw(void *u, gh0st_ui *ui) {
        guard([&] {
            Ui w(ui);
            p(u)->draw(w);
        });
    }
    static void icon(void *u, gh0st_text *out) {
        guard([&] { gh0st_text_set(out, str(p(u)->icon())); });
    }
    static void context(void *u, gh0st_text *out) {
        guard([&] {
            if (auto c = p(u)->context()) gh0st_text_set(out, str(*c));
        });
    }
    static void about(void *u, gh0st_text *out) {
        guard([&] { gh0st_text_set(out, str(p(u)->about())); });
    }
    static void status(void *u, gh0st_text *out, uint32_t *tone) {
        guard([&] {
            if (auto s = p(u)->status()) {
                gh0st_text_set(out, str(s->word));
                *tone = static_cast<uint32_t>(s->tone);
            }
        });
    }
    static void bars(void *u, gh0st_bars *b) {
        guard([&] {
            Bars w(b);
            p(u)->bars(w);
        });
    }
    static void commands(void *u, gh0st_commands *c) {
        guard([&] {
            Commands w(c);
            p(u)->commands(w);
        });
    }
    static bool typing(void *u) {
        return guard_or(false, [&] { return p(u)->typing(); });
    }

    template <typename F> static void with(void *u, gh0st_cx *c, F &&f) {
        guard([&] {
            Cx cx(c, p(u));
            f(*p(u), cx);
        });
    }

    static void start(void *u, gh0st_cx *c) {
        with(u, c, [](Page &pg, Cx &cx) { pg.start(cx); });
    }
    static void stop(void *u, gh0st_cx *c) {
        with(u, c, [](Page &pg, Cx &cx) { pg.stop(cx); });
    }
    static void covered(void *u, gh0st_cx *c) {
        with(u, c, [](Page &pg, Cx &cx) { pg.covered(cx); });
    }
    static void uncovered(void *u, gh0st_cx *c) {
        with(u, c, [](Page &pg, Cx &cx) { pg.uncovered(cx); });
    }
    static void front(void *u, gh0st_cx *c, bool f) {
        with(u, c, [&](Page &pg, Cx &cx) { pg.front(f, cx); });
    }
    static void key(void *u, gh0st_cx *c, const gh0st_key *k) {
        with(u, c, [&](Page &pg, Cx &cx) { pg.key(Key(*k), cx); });
    }
    static bool back(void *u, gh0st_cx *c) {
        return guard_or(true, [&] {
            Cx cx(c, p(u));
            return p(u)->back(cx);
        });
    }
    static void command(void *u, gh0st_cx *c, uint32_t id, const gh0st_step *s) {
        with(u, c, [&](Page &pg, Cx &cx) {
            pg.command(id, Step{static_cast<Step::Kind>(s->kind), s->n}, cx);
        });
    }
    static void answer(void *u, gh0st_cx *c, uint32_t id, uint32_t kind, const gh0st_str *text) {
        with(u, c, [&](Page &pg, Cx &cx) {
            Answer a{static_cast<Answer::Kind>(kind), view(*text)};
            auto it = pg.answers_.find(id);
            if (it == pg.answers_.end()) return pg.answer(id, a, cx);
            auto fn = std::move(it->second);
            pg.answers_.erase(it);
            fn(cx, a);
        });
    }
    static void timer(void *u, gh0st_cx *c, uint64_t id) {
        with(u, c, [&](Page &pg, Cx &cx) {
            auto it = pg.timers_.find(id);
            if (it == pg.timers_.end()) return pg.timer(id, cx);
            // A copy: the function may cancel its own timer, which frees
            // the one in the map.
            if (!it->second.once) {
                auto fn = it->second.fn;
                return fn(cx);
            }
            auto fn = std::move(it->second.fn);
            pg.timers_.erase(it);
            fn(cx);
        });
    }
    static void job(void *u, gh0st_cx *c, uint64_t id, const gh0st_job_event *e) {
        with(u, c, [&](Page &pg, Cx &cx) {
            JobEvent ev{static_cast<JobEvent::Kind>(e->kind), view(e->line),
                        e->has_code ? std::optional<int>(e->code) : std::nullopt};
            auto it = pg.jobs_.find(id);
            if (it == pg.jobs_.end()) return pg.job(id, ev, cx);
            if (ev.kind != JobEvent::Done) {
                auto fn = it->second;
                return fn(cx, ev);
            }
            auto fn = std::move(it->second);
            pg.jobs_.erase(it);
            fn(cx, ev);
        });
    }
    static void ready(void *u, gh0st_cx *c, uint64_t w) {
        with(u, c, [&](Page &pg, Cx &cx) { pg.ready(w, cx); });
    }
    static void opened(void *u, gh0st_cx *c, const gh0st_str *paths, size_t n) {
        with(u, c, [&](Page &pg, Cx &cx) {
            std::vector<std::string_view> v;
            for (size_t i = 0; i < n; i++) v.push_back(view(paths[i]));
            pg.opened(v, cx);
        });
    }
    static void network_changed(void *u, gh0st_cx *c) {
        with(u, c, [](Page &pg, Cx &cx) { pg.network_changed(cx); });
    }
    static void low_memory(void *u, gh0st_cx *c, uint8_t level) {
        with(u, c, [&](Page &pg, Cx &cx) { pg.low_memory(level, cx); });
    }
    static void locked(void *u, gh0st_cx *c, bool on) {
        with(u, c, [&](Page &pg, Cx &cx) { pg.locked(on, cx); });
    }
    static bool pointer(void *u, gh0st_cx *c, const gh0st_pointer *e) {
        return guard_or(false, [&] {
            Cx cx(c, p(u));
            return p(u)->pointer(Pointer(*e), cx);
        });
    }

    static const gh0st_page_vtable &vtable() {
        static const gh0st_page_vtable v = [] {
            gh0st_page_vtable t{};
            t.size = sizeof t;
            t.destroy = destroy;
            t.title = title;
            t.draw = draw;
            t.icon = icon;
            t.context = context;
            t.about = about;
            t.status = status;
            t.bars = bars;
            t.commands = commands;
            t.typing = typing;
            t.start = start;
            t.stop = stop;
            t.covered = covered;
            t.uncovered = uncovered;
            t.front = front;
            t.key = key;
            t.back = back;
            t.command = command;
            t.answer = answer;
            t.timer = timer;
            t.job = job;
            t.ready = ready;
            t.opened = opened;
            t.network_changed = network_changed;
            t.low_memory = low_memory;
            t.locked = locked;
            t.pointer = pointer;
            return t;
        }();
        return v;
    }
};

} // namespace detail

inline void Cx::push(std::unique_ptr<Page> page) {
    // The library owns the page from here, even if the push fails.
    gh0st_cx_push(c_, &detail::Hooks::vtable(), page.release());
}

inline void Cx::ask(const Dialog &d, std::function<void(Cx &, const Answer &)> then) {
    // Ids from 0xfff00000 up are this wrapper's: a page's own stay below.
    uint32_t id = 0xfff00000u | (page_->next_answer_++ & 0xfffffu);
    page_->answers_[id] = std::move(then);
    gh0st_cx_ask(c_, id, &d.d);
}

inline uint64_t Cx::after(uint64_t ms, std::function<void(Cx &)> fn) {
    uint64_t id = gh0st_cx_after(c_, ms);
    if (id) page_->timers_[id] = Page::Timer{std::move(fn), true};
    return id;
}

inline uint64_t Cx::every(uint64_t ms, std::function<void(Cx &)> fn) {
    uint64_t id = gh0st_cx_every(c_, ms);
    if (id) page_->timers_[id] = Page::Timer{std::move(fn), false};
    return id;
}

inline void Cx::cancel(uint64_t timer) {
    page_->timers_.erase(timer);
    gh0st_cx_cancel(c_, timer);
}

inline uint64_t Cx::spawn(const std::vector<std::string_view> &argv,
                          std::function<void(Cx &, const JobEvent &)> fn) {
    uint64_t id = spawn(argv);
    if (id) page_->jobs_[id] = std::move(fn);
    return id;
}

inline uint64_t Cx::net_tool(const std::vector<std::string_view> &argv,
                             std::function<void(Cx &, const JobEvent &)> fn) {
    uint64_t id = net_tool(argv);
    if (id) page_->jobs_[id] = std::move(fn);
    return id;
}

// Runs the app whose first page is `page`, until it ends. Pass main's
// argc and argv: `--sim DIR` runs it on a PC. Returns the exit code, or a
// GH0ST_ERR_ code when the library refused to start. An exception that
// left a hook is thrown again here, once every page has stopped.
inline int run(std::unique_ptr<Page> page, int argc = 0, char **argv = nullptr) {
    Page *p = page.release();
    int r = gh0st_run_v(GH0ST_SDK_MAJOR, &detail::Hooks::vtable(), p, argc,
                        const_cast<const char *const *>(argv));
    if (r == GH0ST_ERR_MAJOR || r == GH0ST_ERR_ARG || r == GH0ST_ERR_BUSY) delete p;
    if (auto e = std::exchange(detail::failure(), nullptr)) std::rethrow_exception(e);
    return r;
}

} // namespace gh0st

#endif // GH0ST_APP_HPP
