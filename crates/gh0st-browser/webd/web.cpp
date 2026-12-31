#include "web.h"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <utility>

namespace webd {
namespace {

const char *VERSION = "2";
const char *WORLD = "gh0st";
const char PAGE_JS[] = {
#include "page_js.inc"
    , 0};

// The panel shows no more, and each frame costs CPU.
const int FPS = 30;
// How far past the screen a jump looks, in screen pixels.
const int REACH = 90;
// The longest a jump waits for the page it scrolled to be painted.
const int SPOT_MS = 600;
// A page this late with a scroll has its picture moved on without it.
const int LATE_MS = 80;
const int BLANK_MS = 500;
// WebKit takes a touchpad's scroll this many times over.
const double TOUCHPAD = 2.5;
const size_t PART = 2000;
const size_t VALUE_MAX = 200000;
// Text fits the screen with this much left at its sides, in a page laid
// out wider.
const int SIDES = 16;
// The text's edge moves a close-up only while it is new, in microseconds.
const gint64 ALIGN_US = 400000;

const char *PHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 "
                    "(KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1";
const char *COMPUTER = "Mozilla/5.0 (X11; Linux aarch64) AppleWebKit/605.1.15 (KHTML, like Gecko) "
                       "Version/26.0 Safari/605.1.15";

long envInt(const char *name, long otherwise)
{
    const char *v = getenv(name);
    return v && *v ? atol(v) : otherwise;
}

uint16_t rgb565(uint32_t p)
{
    return ((p >> 8) & 0xf800) | ((p >> 5) & 0x07e0) | ((p >> 3) & 0x001f);
}

std::string prop(JSCValue *o, const char *name)
{
    Js v(jsc_value_object_get_property(o, name));
    if (!v || jsc_value_is_undefined(v.get()) || jsc_value_is_null(v.get()))
        return {};
    g_autofree char *s = jsc_value_to_string(v.get());
    return s ? s : "";
}

double number(JSCValue *o, const char *name)
{
    Js v(jsc_value_object_get_property(o, name));
    double d = v ? jsc_value_to_double(v.get()) : 0;
    return std::isfinite(d) ? std::clamp(d, -1e6, 1e6) : 0;
}

// How many processes the kernel has killed for want of memory.
long kills()
{
    long n = 0;
    if (FILE *f = fopen("/proc/vmstat", "r")) {
        char line[80];
        while (fgets(line, sizeof line, f) && sscanf(line, "oom_kill %ld", &n) != 1)
            continue;
        fclose(f);
    }
    return n;
}

// One colour all over.
bool blank(const Frame &f)
{
    for (int y = 0; y < f.h; y++) {
        const uint32_t *row = f.px + size_t(y) * f.stride;
        for (int x = 0; x < f.w; x++)
            if (row[x] != f.px[0])
                return false;
    }
    return true;
}

} // namespace

int num(const Fields &f, size_t i)
{
    return i < f.size() ? atoi(f[i].c_str()) : 0;
}

std::string str(const Fields &f, size_t i)
{
    return i < f.size() ? gh0st::pathOf(f[i]) : std::string();
}

std::string cut(const char *s, size_t max)
{
    std::string t = s && g_utf8_validate(s, -1, nullptr) ? s : "";
    if (t.size() > max) {
        while (max && (t[max] & 0xc0) == 0x80)
            max--;
        t.resize(max);
    }
    return t;
}

std::string hostOf(const char *url)
{
    g_autoptr(GUri) u = url ? g_uri_parse(url, G_URI_FLAGS_PARSE_RELAXED, nullptr) : nullptr;
    const char *h = u ? g_uri_get_host(u) : nullptr;
    // GUri leaves the brackets of an IPv6 address out.
    return !h ? "" : strchr(h, ':') ? "[" + std::string(h) + "]" : h;
}

bool isWeb(const char *url)
{
    return url && (g_ascii_strncasecmp(url, "http://", 7) == 0 || g_ascii_strncasecmp(url, "https://", 8) == 0);
}

void Web::toView(double &x, double &y) const
{
    if (close) {
        x += panX;
        y += panY;
    } else {
        x *= wide();
        y *= wide();
    }
}

void Web::toScreen(double &x, double &y) const
{
    if (close) {
        x -= panX;
        y -= panY;
    } else {
        x /= wide();
        y /= wide();
    }
}

void Web::frame(const Frame &f)
{
    if (f.w != w * wide() || f.h != h * wide())
        return; // Painted before the size changed.
    if (!f.again) {
        painted = pageY * zoom();
        if (goal == painted)
            ahead = false;
        overdue(goal != painted);
    }
    int k = scale(), ox = close ? panX : 0, oy = (close ? panY : 0) + lead();
    if (fresh) {
        if (blank(f))
            return;
        fresh = false;
    }
    slot = (slot + 1) % ring.slots();
    uint32_t seq = ring.write(slot, w, h, [&](uint16_t *out) {
        for (int y = 0; y < h; y++) {
            int from = oy + y * k;
            if (from < 0 || from + k > f.h) {
                // Not painted yet: plain, in the colour of the page's side.
                out = std::fill_n(out, w, rgb565(f.px[from < 0 ? 0 : size_t(f.h - 1) * f.stride]));
                continue;
            }
            const uint32_t *row = f.px + size_t(from) * f.stride + ox;
            if (k == 1) {
                for (int x = 0; x < w; x++)
                    *out++ = rgb565(row[x]);
                continue;
            }
            for (int x = 0; x < w; x++) {
                uint32_t rb = 0, g = 0;
                for (int j = 0; j < WIDE; j++)
                    for (int i = 0; i < WIDE; i++) {
                        uint32_t p = row[size_t(j) * f.stride + x * WIDE + i];
                        rb += p & 0xff00ff;
                        g += (p >> 8) & 0xff;
                    }
                const uint32_t n = WIDE * WIDE;
                *out++ = rgb565(((rb >> 16) / n) << 16 | (g / n) << 8 | (rb & 0xffff) / n);
            }
        }
    });
    if (seq)
        say({"frame", std::to_string(slot), std::to_string(seq)});
}

void Web::size()
{
    wpe_toplevel_resize(wpe_view_get_toplevel(view()), w * wide(), h * wide());
}

static guint32 stamp() { return static_cast<guint32>(g_get_monotonic_time() / 1000); }

void Web::pointer(int sx, int sy)
{
    double x = sx, y = sy;
    toView(x, y);
    WPEEvent *e = wpe_event_pointer_move_new(WPE_EVENT_POINTER_MOVE, view(), WPE_INPUT_SOURCE_MOUSE,
                                             stamp(), WPEModifiers(0), x, y, 0, 0);
    wpe_view_event(view(), e);
    wpe_event_unref(e);
    at[0] = sx;
    at[1] = sy;
}

void Web::click(int sx, int sy)
{
    dialogs = 0;
    pointer(sx, sy);
    double x = sx, y = sy;
    toView(x, y);
    for (auto t : {WPE_EVENT_POINTER_DOWN, WPE_EVENT_POINTER_UP}) {
        WPEEvent *e = wpe_event_pointer_button_new(
            t, view(), WPE_INPUT_SOURCE_MOUSE, stamp(),
            t == WPE_EVENT_POINTER_UP ? WPE_MODIFIER_POINTER_BUTTON1 : WPEModifiers(0),
            WPE_BUTTON_PRIMARY, x, y, t == WPE_EVENT_POINTER_DOWN ? 1 : 0);
        wpe_view_event(view(), e);
        wpe_event_unref(e);
    }
}

// Many small scrolls between two frames go to the page as one.
void Web::scroll()
{
    scrolling = 0;
    double dx = owedX, dy = owedY;
    owedX = owedY = 0;
    if (close) {
        // Around the part of the page on the screen first.
        int nx = std::clamp(panX + int(dx), 0, w * (WIDE - 1));
        int ny = std::clamp(panY + int(dy), 0, h * (WIDE - 1));
        dx -= nx - panX;
        dy -= ny - panY;
        if (nx != panX || ny != panY) {
            panX = nx;
            panY = ny;
            where();
            again(view());
        }
    } else {
        dx *= scale();
        dy *= scale();
    }
    if (dx == 0 && dy == 0)
        return;
    int end = pageMax * zoom();
    // What was past the end is forgotten as it turns round.
    if (restY * dy < 0 && (goal == 0 || goal == end))
        restY = 0;
    restX += dx;
    restY += dy;
    goal = std::clamp(goal + int(dy), 0, std::max(end, 0));
    push();
    if (ahead) {
        where();
        again(view());
    }
}

// Scrolls the page by all that waits, once it is done with the last one.
void Web::push()
{
    if (moving || (restX == 0 && restY == 0))
        return;
    double x = at[0], y = at[1];
    toView(x, y);
    WPEEvent *e = wpe_event_scroll_new(view(), WPE_INPUT_SOURCE_MOUSE, stamp(), WPEModifiers(0),
                                       -std::exchange(restX, 0) / TOUCHPAD,
                                       -std::exchange(restY, 0) / TOUCHPAD, TRUE, FALSE, x, y);
    wpe_view_event(view(), e);
    wpe_event_unref(e);
    moving = true;
    from = pageY;
    if (!late)
        overdue(true);
    // The scroll takes another way there and may come second: a timer in the
    // page runs after both.
    static const char JS[] = "await new Promise(r => setTimeout(r, 0)); return gh0st.whereabouts();";
    using Asked = std::pair<Web *, unsigned>;
    webkit_web_view_call_async_javascript_function(
        web, JS, -1, nullptr, WORLD, nullptr, nullptr,
        +[](GObject *o, GAsyncResult *r, gpointer p) {
            std::unique_ptr<Asked> a(static_cast<Asked *>(p));
            Js v(webkit_web_view_call_async_javascript_function_finish(WEBKIT_WEB_VIEW(o), r, nullptr));
            g_autofree char *s = v ? jsc_value_to_string(v.get()) : nullptr;
            if (a->first->pages == a->second)
                a->first->moved(s);
        },
        new Asked(this, pages));
}

// The page has scrolled, and is at `s`: how far down, and how far it goes.
void Web::moved(const char *s)
{
    moving = false;
    int y = pageY, max = pageMax;
    if (!s || sscanf(s, "%d %d", &y, &max) != 2)
        restX = restY = 0;
    still = y == from && std::abs(goal - from * zoom()) > 1;
    pageMax = max;
    goal = std::clamp(int(y * zoom()) + int(restY), 0, int(max * zoom()));
    if (restX != 0 || restY != 0)
        return push();
    if (std::exchange(clickDue, false))
        click(clickAt[0], clickAt[1]);
    if (goal != painted)
        return; // Its picture is on the way.
    overdue(false);
    if (std::exchange(ahead, false)) {
        where();
        again(view());
    }
}

void Web::overdue(bool on)
{
    if (late)
        g_source_remove(std::exchange(late, 0));
    if (on)
        late = g_timeout_add(
            LATE_MS,
            +[](gpointer p) -> gboolean {
                auto *self = static_cast<Web *>(p);
                self->late = 0;
                if (self->still || self->ahead || self->goal == self->painted)
                    return G_SOURCE_REMOVE;
                self->ahead = true;
                self->where();
                again(self->view());
                return G_SOURCE_REMOVE;
            },
            this);
}

// Another page, or a place none of the scrolls take it to.
void Web::rest()
{
    pages++;
    moving = ahead = still = clickDue = false;
    restX = restY = 0;
    goal = painted = pageY * zoom();
    overdue(false);
}

void Web::key(const std::string &name)
{
    dialogs = 0;
    struct Known {
        const char *name;
        guint sym, code;
    };
    static const Known KEYS[] = {
        {"Return", 0xff0d, 36},  {"Up", 0xff52, 111},   {"Down", 0xff54, 116},
        {"Left", 0xff51, 113},   {"Right", 0xff53, 114}, {"Escape", 0xff1b, 9},
        {"BackSpace", 0xff08, 22}, {"Tab", 0xff09, 23}, {"Delete", 0xffff, 119},
        {"space", 0x20, 65},
    };
    guint sym = 0, code = 0;
    for (const Known &k : KEYS)
        if (name == k.name) {
            sym = k.sym;
            code = k.code;
        }
    if (!sym) {
        // A character, by itself.
        gunichar c = g_utf8_get_char_validated(name.c_str(), -1);
        if (c == gunichar(-1) || c == gunichar(-2) || c < 0x20)
            return;
        sym = c < 0x100 ? c : 0x01000000 | c;
    }
    for (auto t : {WPE_EVENT_KEYBOARD_KEY_DOWN, WPE_EVENT_KEYBOARD_KEY_UP}) {
        WPEEvent *e = wpe_event_keyboard_new(t, view(), WPE_INPUT_SOURCE_KEYBOARD, stamp(),
                                             WPEModifiers(0), code, sym);
        wpe_view_event(view(), e);
        wpe_event_unref(e);
    }
}

void Web::eval(const std::string &js, std::function<void(const char *)> then)
{
    auto *f = new std::function<void(const char *)>(std::move(then));
    webkit_web_view_evaluate_javascript(
        web, js.c_str(), js.size(), WORLD, nullptr, nullptr,
        +[](GObject *o, GAsyncResult *r, gpointer p) {
            std::unique_ptr<std::function<void(const char *)>> f(
                static_cast<std::function<void(const char *)> *>(p));
            g_autoptr(GError) e = nullptr;
            Js v(webkit_web_view_evaluate_javascript_finish(WEBKIT_WEB_VIEW(o), r, &e));
            g_autofree char *s = v ? jsc_value_to_string(v.get()) : nullptr;
            if (*f)
                (*f)(s);
        },
        f);
}

void Web::jump(const std::string &dir, int sx, int sy)
{
    if (dir != "left" && dir != "right" && dir != "up" && dir != "down")
        return say({"spot", "none"});
    double x = sx, y = sy, z = zoom();
    toView(x, y);
    char js[200];
    snprintf(js, sizeof js, "gh0st.jump('%s',%.1f,%.1f,%.1f,%.1f,%.1f)", dir.c_str(), x / z, y / z,
             REACH * scale() / z, w * scale() / z, h * scale() / z);
    eval(js, [this](const char *s) {
        if (!s || strcmp(s, "later"))
            return land(s ? s : "none");
        // The page may go before it says: every jump gets an answer.
        if (spotDue) {
            g_source_remove(spotDue);
            land("none");
        }
        spotDue = g_timeout_add(
            SPOT_MS,
            +[](gpointer p) -> gboolean {
                static_cast<Web *>(p)->spotDue = 0;
                static_cast<Web *>(p)->land("none");
                return G_SOURCE_REMOVE;
            },
            this);
    });
}

// Close up on a desktop page, brings a place of the view onto the screen.
void Web::look(double x, double y, double x1, double y1)
{
    if (!close)
        return;
    double cx = (x + x1) / 2, cy = (y + y1) / 2;
    if (cx < panX + 16 || cx > panX + w - 16)
        panX = std::clamp(int(cx) - w / 2, 0, w * (WIDE - 1));
    if (cy < panY + 16 || cy > panY + h - 16)
        panY = std::clamp(int(cy) - h / 2, 0, h * (WIDE - 1));
    where();
    again(view());
}

// Where the screen is on the page, and how far it can go, in screen
// pixels at this zoom.
void Web::where()
{
    int y = ahead ? goal : int(pageY * zoom()), max = int(pageMax * zoom());
    auto n = [](int i) { return std::to_string(i); };
    if (close)
        say({"at", n(y + panY), n(max + h * (WIDE - 1)), n(panX), n(w * (WIDE - 1)), "1"});
    else
        say({"at", n(y / wide()), n(max / wide()), "0", "0", "0"});
}

// Close up from the page's place at (left, top) of the screen, or back to
// the page's whole width. The pointer, at (sx, sy), stays on what it was
// on: `point` says where that is now.
void Web::zoomTo(bool in, int sx, int sy, int left, int top)
{
    double x = sx, y = sy;
    toView(x, y);
    if (in && !close) {
        panX = std::clamp(left * WIDE, 0, w * (WIDE - 1));
        panY = std::clamp(top * WIDE, 0, h * (WIDE - 1));
        align(x, y);
    }
    close = in;
    zooms++;
    where();
    toScreen(x, y);
    say({"point", std::to_string(int(x)), std::to_string(int(y))});
    again(view());
}

// The close-up lines up with the text at (x, y) of the view, so its lines
// start on the screen. A busy page answers late, and stays as it is.
void Web::align(double x, double y)
{
    double z = zoom();
    char js[120];
    snprintf(js, sizeof js, "gh0st.column(%.1f,%.1f,%.1f)", x / z, y / z, w / z);
    eval(js, [this, x, y, z, px = panX, py = panY, was = zooms + 1, at = g_get_monotonic_time()](const char *s) {
        if (!s || !*s || !close || zooms != was || g_get_monotonic_time() - at > ALIGN_US)
            return;
        // The user has moved on across the page.
        if (panX != px || panY != py)
            return;
        int to = std::clamp(int(atof(s) * z) - SIDES / 2, 0, w * (WIDE - 1));
        if (to == panX || std::abs(to - panX) > w / 2 || x < to || x >= to + w)
            return;
        panX = to;
        where();
        double sx = x, sy = y;
        toScreen(sx, sy);
        say({"point", std::to_string(int(sx)), std::to_string(int(sy))});
        again(view());
    });
}

// A video fills the screen, laid out no larger than that is.
void Web::fill(bool on)
{
    if (on == full)
        return;
    if (on)
        wasClose = std::exchange(close, false);
    else
        close = wasClose;
    full = on;
    if (desktop)
        size();
    say({"full", on ? "1" : "0"});
    where();
}

// A jump's answer, from page.js in the page's own pixels.
void Web::land(const char *s)
{
    char kind[16];
    double x, y, w, h;
    if (sscanf(s, "%15s %lf %lf %lf %lf", kind, &x, &y, &w, &h) != 5)
        return say({"spot", "none"});
    double z = zoom(), x1 = (x + w) * z, y1 = (y + h) * z;
    x *= z;
    y *= z;
    look(x, y, x1, y1);
    toScreen(x, y);
    toScreen(x1, y1);
    auto n = [](double d) { return std::to_string(int(std::lround(d))); };
    say({"spot", kind, n(x), n(y), n(x1 - x), n(y1 - y)});
}

// Fields.

void Web::queue(std::string c)
{
    waiting.push_back(std::move(c));
    answer();
}

// The oldest command for the open field, if its poll waits.
void Web::answer()
{
    if (!poll || waiting.empty())
        return;
    // Only the newest of the texts in a row matters.
    while (waiting.size() > 1 && waiting[0].rfind("set\t", 0) == 0 &&
           waiting[1].rfind("set\t", 0) == 0)
        waiting.pop_front();
    JSCContext *c = jsc_context_new();
    Js v(jsc_value_new_string(c, waiting.front().c_str()));
    waiting.pop_front();
    WebKitScriptMessageReply *r = std::exchange(poll, nullptr);
    webkit_script_message_reply_return_value(r, v.get());
    webkit_script_message_reply_unref(r);
    g_object_unref(c);
}

void Web::endField(bool tell)
{
    if (poll) {
        webkit_script_message_reply_return_error_message(poll, "over");
        webkit_script_message_reply_unref(poll);
        poll = nullptr;
    }
    waiting.clear();
    if (id && tell)
        say({"gone", std::to_string(id)});
    if (id)
        id++;
}

void Web::value(const std::string &text, unsigned rev)
{
    std::string s = g_utf8_validate(text.c_str(), -1, nullptr) ? text : "";
    if (s.size() > VALUE_MAX)
        s.clear();
    size_t from = 0;
    do {
        size_t n = std::min(PART, s.size() - from);
        while (from + n < s.size() && (s[from + n] & 0xc0) == 0x80)
            n--;
        bool more = from + n < s.size();
        say({"value", std::to_string(id), std::to_string(rev), more ? "1" : "0",
             gh0st::pathField(s.substr(from, n))});
        from += n;
    } while (from < s.size());
}

void Web::field(JSCValue *m, WebKitScriptMessageReply *r)
{
    // A field that takes over from another answers the one before.
    unsigned next = id + 1;
    endField(false);
    id = std::max(next, 1u);
    double z = zoom(), x = number(m, "x") * z, y = number(m, "y") * z;
    double x1 = x + number(m, "w") * z, y1 = y + number(m, "h") * z;
    if (prop(m, "framed") == "true") {
        // A frame doesn't know where it is. The click does.
        x = x1 = at[0];
        y = y1 = at[1];
        toView(x, y);
        toView(x1, y1);
        if (!close && at[1] > room - 20) {
            owedY += at[1] - room / 2;
            y = y1 = room / 2;
            scroll();
        }
    }
    if (desktop) {
        // Typing is done close up, whatever the view was.
        close = true;
        panX = std::clamp(int(x) - 8, 0, w * (WIDE - 1));
        panY = std::clamp(int((y + y1) / 2) - room / 2, 0, h * (WIDE - 1));
        where();
        again(view());
    }
    toScreen(x, y);
    toScreen(x1, y1);
    auto n = [](double d) { return std::to_string(int(std::lround(d))); };
    say({"field", std::to_string(id), prop(m, "kind"), n(number(m, "max")),
         prop(m, "more") == "true" ? "1" : "0", n(x), n(y), n(x1 - x), n(y1 - y),
         gh0st::pathField(prop(m, "label")), gh0st::pathField(prop(m, "hint")),
         prop(m, "login") == "true" ? "1" : "0", gh0st::pathField(cut(prop(m, "who").c_str(), 200))});
    value(prop(m, "text"), 0);
    poll = webkit_script_message_reply_ref(r);
    answer();
}

// What page.js says. A field and its polls wait for their answers; the
// rest get theirs at once.
void Web::heard(JSCValue *m, WebKitScriptMessageReply *r)
{
    std::string t = jsc_value_is_object(m) ? prop(m, "t") : "";
    if (t == "field")
        return field(m, r);
    if (t == "poll") {
        if (poll)
            webkit_script_message_reply_unref(poll);
        poll = webkit_script_message_reply_ref(r);
        return answer();
    }
    if (t == "value" && id) {
        value(prop(m, "text"), unsigned(number(m, "rev")));
    } else if (t == "gone") {
        endField(true);
    } else if (t == "enter") {
        endField(false);
        key("Return");
    } else if (t == "spot") {
        if (spotDue) {
            g_source_remove(std::exchange(spotDue, 0));
            land(prop(m, "s").c_str());
        }
    } else if (t == "full") {
        fill(prop(m, "on") == "true");
    } else if (t == "media") {
        std::string s = prop(m, "s");
        say({"media", s.rfind("true", 0) == 0 ? "1" : "0", s == "true true" ? "1" : "0"});
    } else if (t == "at") {
        int y = 0, max = 0;
        if (sscanf(prop(m, "at").c_str(), "%d %d", &y, &max) == 2) {
            pageY = y;
            pageMax = max;
            if (!moving && !ahead)
                goal = y * zoom();
            // A kept page is tall enough at last.
            if (backTo && max >= backTo)
                eval("scrollTo({top:" + std::to_string(std::exchange(backTo, 0)) + ",behavior:'instant'})");
            where();
        }
    }
    // A desktop page is moved by its view, not scrolled.
    Js v(jsc_value_new_number(jsc_value_get_context(m), t == "room" && !desktop ? room / zoom() : 0));
    webkit_script_message_reply_return_value(r, v.get());
}

// Setting up.

void Web::hello(int width, int height, int typingRoom)
{
    size_t px = size_t(std::max(width, 0)) * std::max(height, 0);
    if (px && px <= ring.slotPx()) {
        w = width;
        h = height;
    }
    room = std::clamp(typingRoom, 40, h);
    size();
    styles();
    char engine[48];
    snprintf(engine, sizeof engine, "WPE WebKit %u.%u.%u", webkit_get_major_version(),
             webkit_get_minor_version(), webkit_get_micro_version());
    say({"hello", VERSION, engine});
}

void Web::nav()
{
    say({"nav", webkit_web_view_can_go_back(web) ? "1" : "0",
         webkit_web_view_can_go_forward(web) ? "1" : "0"});
}

void Web::fail(GError *e)
{
    const char *word = "other";
    if (e->domain == G_RESOLVER_ERROR) {
        bool up = g_network_monitor_get_network_available(g_network_monitor_get_default());
        word = up ? "notfound" : "offline";
    } else if (e->domain == G_TLS_ERROR) {
        word = "unsafe";
    } else if (e->domain == G_IO_ERROR) {
        switch (e->code) {
        case G_IO_ERROR_NETWORK_UNREACHABLE:
        case G_IO_ERROR_HOST_UNREACHABLE:
            word = "offline";
            break;
        case G_IO_ERROR_TIMED_OUT:
            word = "timeout";
            break;
        case G_IO_ERROR_CONNECTION_REFUSED:
        case G_IO_ERROR_CONNECTION_CLOSED:
            word = "refused";
            break;
        }
    }
    say({"fail", word, gh0st::pathField(e->message)});
}

// WebKit's features by name: drawing is on the CPU, what the device has no
// use for stays off, and nothing of a video loads before it is played.
static void features(WebKitSettings *s)
{
    // A service worker is a process of its own, 30 MB, for push and offline.
    static const char *OFF[] = {"HardwareAcceleration", "AcceleratedCompositing",
                                "CanvasUsesAcceleratedDrawing", "AcceleratedDrawing",
                                "MediaDataLoadsAutomatically", "MediaPreloading",
                                "ServiceWorkers"};
    static const char *ON[] = {"RequiresUserGestureForMediaPlayback", "RequiresUserGestureForVideoPlayback",
                               "RequiresUserGestureToLoadVideo"};
    WebKitFeatureList *all = webkit_settings_get_all_features();
    for (gsize i = 0; i < webkit_feature_list_get_length(all); i++) {
        WebKitFeature *f = webkit_feature_list_get(all, i);
        for (const char *off : OFF)
            if (!strcmp(webkit_feature_get_identifier(f), off))
                webkit_settings_set_feature_enabled(s, f, FALSE);
        for (const char *on : ON)
            if (!strcmp(webkit_feature_get_identifier(f), on))
                webkit_settings_set_feature_enabled(s, f, TRUE);
    }
    webkit_feature_list_unref(all);
    webkit_settings_set_enable_page_cache(s, FALSE);
    webkit_settings_set_enable_webgl(s, FALSE);
    webkit_settings_set_enable_webaudio(s, FALSE);
    webkit_settings_set_enable_webrtc(s, FALSE);
    webkit_settings_set_enable_smooth_scrolling(s, FALSE);
    webkit_settings_set_enable_developer_extras(s, FALSE);
    webkit_settings_set_javascript_can_open_windows_automatically(s, FALSE);
    webkit_settings_set_user_agent(s, COMPUTER);
}

bool Web::start(const char *data, const char *cache, const char *libDir)
{
    lib = libDir;
    WPEDisplay *d = screen = display([this](const Frame &f) { frame(f); }, FPS);
    if (!d)
        return false;
    // Animations a site can leave out, it should.
    GVariant *still = g_variant_new_boolean(TRUE);
    wpe_settings_set_value(wpe_display_get_settings(d), WPE_SETTING_REDUCED_MOTION, still,
                           WPE_SETTINGS_SOURCE_APPLICATION, nullptr);

    WebKitMemoryPressureSettings *mp = webkit_memory_pressure_settings_new();
    // WebKit counts its own code here, about 80 MB. Past a threshold it throws
    // away layout and pictures twice a minute, and each time costs seconds.
    webkit_memory_pressure_settings_set_memory_limit(mp, envInt("GH0ST_WEB_LIMIT", 500));
    webkit_memory_pressure_settings_set_kill_threshold(mp, 0);
    webkit_memory_pressure_settings_set_strict_threshold(mp, 0.7);
    webkit_memory_pressure_settings_set_conservative_threshold(mp, 0.45);
    webkit_network_session_set_memory_pressure_settings(mp);
    ctx = WEBKIT_WEB_CONTEXT(
        g_object_new(WEBKIT_TYPE_WEB_CONTEXT, "memory-pressure-settings", mp, nullptr));
    webkit_memory_pressure_settings_free(mp);
    webkit_web_context_set_cache_model(ctx, WEBKIT_CACHE_MODEL_DOCUMENT_VIEWER);
    blocker();

    if (data && *data && cache && *cache) {
        dir = data;
        net = webkit_network_session_new(data, cache);
        g_autofree char *jar = g_build_filename(data, "cookies.sqlite", nullptr);
        webkit_cookie_manager_set_persistent_storage(webkit_network_session_get_cookie_manager(net),
                                                     jar, WEBKIT_COOKIE_PERSISTENT_STORAGE_SQLITE);
    } else {
        net = webkit_network_session_new_ephemeral();
    }
    webkit_network_session_set_itp_enabled(net, TRUE);
    watchDownloads(net);

    content = webkit_user_content_manager_new();
    WebKitUserScript *js = webkit_user_script_new_for_world(
        PAGE_JS, WEBKIT_USER_CONTENT_INJECT_ALL_FRAMES, WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START,
        WORLD, nullptr, nullptr);
    webkit_user_content_manager_add_script(content, js);
    webkit_user_script_unref(js);
    styles();
    g_signal_connect(content, "script-message-with-reply-received::gh0st",
                     G_CALLBACK(+[](WebKitUserContentManager *, JSCValue *m, WebKitScriptMessageReply *r,
                                    gpointer p) -> gboolean {
                         static_cast<Web *>(p)->heard(m, r);
                         return TRUE;
                     }),
                     this);
    webkit_user_content_manager_register_script_message_handler_with_reply(content, "gh0st", WORLD);

    settings = webkit_settings_new();
    features(settings);
    show(false);
    return true;
}

// What every page is given.
void Web::styles()
{
    // The app draws where the page is. WebKit's bars fade for seconds, a
    // frame at a time.
    std::string s = "*{scrollbar-width:none!important}";
    // Columns of it would each be a screen wide too. Laying those out is a
    // quarter of the work on a long page.
    if (wrap)
        s += "@media(min-width:" + std::to_string(w * WIDE - 1) +
             "px){*{columns:auto!important}p,li,dt,dd,blockquote,figcaption,h1,h2,h3,h4,h5,h6{max-width:" +
             std::to_string(w - SIDES) + "px!important}}";
    webkit_user_content_manager_remove_all_style_sheets(content);
    WebKitUserStyleSheet *css = webkit_user_style_sheet_new(
        s.c_str(), WEBKIT_USER_CONTENT_INJECT_ALL_FRAMES, WEBKIT_USER_STYLE_LEVEL_USER, nullptr, nullptr);
    webkit_user_content_manager_add_style_sheet(content, css);
    webkit_user_style_sheet_unref(css);
}

// What a new view tells.
void Web::watch()
{
    g_signal_connect(web, "notify::uri", G_CALLBACK(+[](WebKitWebView *v, GParamSpec *, gpointer p) {
                         const char *u = webkit_web_view_get_uri(v);
                         auto *self = static_cast<Web *>(p);
                         if (u)
                             self->say({"url", gh0st::pathField(u)});
                         self->nav();
                     }),
                     this);
    g_signal_connect(web, "notify::title", G_CALLBACK(+[](WebKitWebView *v, GParamSpec *, gpointer p) {
                         const char *t = webkit_web_view_get_title(v);
                         g_autofree char *cut = t ? g_utf8_substring(t, 0, std::min(200L, g_utf8_strlen(t, -1))) : nullptr;
                         static_cast<Web *>(p)->say({"title", gh0st::pathField(cut ? cut : "")});
                     }),
                     this);
    g_signal_connect(web, "notify::estimated-load-progress",
                     G_CALLBACK(+[](WebKitWebView *v, GParamSpec *, gpointer p) {
                         if (!webkit_web_view_is_loading(v))
                             return;
                         int pc = int(webkit_web_view_get_estimated_load_progress(v) * 100);
                         static_cast<Web *>(p)->say({"load", std::to_string(std::clamp(pc, 0, 100))});
                     }),
                     this);
    g_signal_connect(web, "load-changed", G_CALLBACK(+[](WebKitWebView *v, WebKitLoadEvent e, gpointer p) {
                         auto *self = static_cast<Web *>(p);
                         if (e == WEBKIT_LOAD_STARTED)
                             self->reader = std::exchange(self->readerNext, false);
                         if (e == WEBKIT_LOAD_COMMITTED && !self->arrived()) {
                             self->killed = kills();
                             self->endField(true);
                             self->fresh = true;
                             self->close = self->full = false;
                             self->panX = self->panY = self->pageY = self->pageMax = 0;
                             self->rest();
                             const char *u = webkit_web_view_get_uri(v);
                             self->desktop = !self->reader && !self->phone(u);
                             webkit_web_view_set_zoom_level(v, self->desktop ? 1 : self->textSize);
                             self->size();
                             self->say({"desktop", self->desktop ? "1" : "0"});
                             self->where();
                             GTlsCertificateFlags bad = GTlsCertificateFlags(0);
                             bool ok = webkit_web_view_get_tls_info(v, nullptr, &bad) && !bad;
                             bool https = u && g_str_has_prefix(u, "https:");
                             self->say({"secure", ok && https ? "1" : "0"});
                             self->say({"reader", self->reader ? "1" : "0"});
                             self->nav();
                         }
                         if (e == WEBKIT_LOAD_FINISHED) {
                             // An empty page has to show at last.
                             if (self->fresh)
                                 g_timeout_add(
                                     BLANK_MS,
                                     +[](gpointer p) -> gboolean {
                                         auto *self = static_cast<Web *>(p);
                                         if (std::exchange(self->fresh, false))
                                             again(self->view());
                                         return G_SOURCE_REMOVE;
                                     },
                                     self);
                             self->say({"load", "done"});
                             self->nav();
                         }
                     }),
                     this);
    g_signal_connect(web, "load-failed",
                     G_CALLBACK(+[](WebKitWebView *, WebKitLoadEvent, char *, GError *e, gpointer p) -> gboolean {
                         if (!g_error_matches(e, WEBKIT_NETWORK_ERROR, WEBKIT_NETWORK_ERROR_CANCELLED) &&
                             !g_error_matches(e, WEBKIT_POLICY_ERROR,
                                              WEBKIT_POLICY_ERROR_FRAME_LOAD_INTERRUPTED_BY_POLICY_CHANGE))
                             static_cast<Web *>(p)->fail(e);
                         return TRUE;
                     }),
                     this);
    g_signal_connect(web, "load-failed-with-tls-errors",
                     G_CALLBACK(+[](WebKitWebView *, char *, GTlsCertificate *, GTlsCertificateFlags, gpointer p)
                                    -> gboolean {
                         static_cast<Web *>(p)->say({"fail", "unsafe", "certificate"});
                         return TRUE;
                     }),
                     this);
    g_signal_connect(web, "web-process-terminated",
                     G_CALLBACK(+[](WebKitWebView *, WebKitWebProcessTerminationReason r, gpointer p) {
                         auto *self = static_cast<Web *>(p);
                         self->endField(false);
                         self->dropAsks();
                         self->diedAt = self->pageY;
                         bool memory = r == WEBKIT_WEB_PROCESS_EXCEEDED_MEMORY_LIMIT || kills() > self->killed;
                         self->say({"crashed", memory ? "1" : "0"});
                     }),
                     this);
    g_signal_connect(web, "decide-policy",
                     G_CALLBACK(+[](WebKitWebView *, WebKitPolicyDecision *d, WebKitPolicyDecisionType t,
                                    gpointer p) -> gboolean { return static_cast<Web *>(p)->decide(d, t); }),
                     this);
    // Location, camera, notices: no site gets them.
    g_signal_connect(web, "permission-request",
                     G_CALLBACK(+[](WebKitWebView *, WebKitPermissionRequest *r, gpointer) -> gboolean {
                         webkit_permission_request_deny(r);
                         return TRUE;
                     }),
                     nullptr);
    watchAsks();
}

gboolean Web::decide(WebKitPolicyDecision *d, WebKitPolicyDecisionType t)
{
    if (t == WEBKIT_POLICY_DECISION_TYPE_RESPONSE) {
        // A file WebKit can't show is one to save. WebKit's own answer
        // does the same for one the site says to save.
        auto *r = WEBKIT_RESPONSE_POLICY_DECISION(d);
        if (webkit_response_policy_decision_is_mime_type_supported(r) ||
            !webkit_response_policy_decision_is_main_frame_main_resource(r))
            return FALSE;
        webkit_policy_decision_download(d);
        return TRUE;
    }
    WebKitNavigationAction *a =
        webkit_navigation_policy_decision_get_navigation_action(WEBKIT_NAVIGATION_POLICY_DECISION(d));
    WebKitURIRequest *to = webkit_navigation_action_get_request(a);
    const char *u = webkit_uri_request_get_uri(to);
    g_autofree char *scheme = u ? g_uri_parse_scheme(u) : nullptr;
    static const char *OURS[] = {"http", "https", "about", "data", "blob", "javascript", nullptr};
    if (scheme && !g_strv_contains(OURS, scheme)) {
        // Mail, a phone call, another app: not a page that failed.
        if (webkit_navigation_action_is_user_gesture(a))
            say({"other", scheme});
        webkit_policy_decision_ignore(d);
        return TRUE;
    }
    if (t == WEBKIT_POLICY_DECISION_TYPE_NEW_WINDOW_ACTION) {
        // It opens here: one page is live, and Back returns.
        if (webkit_navigation_action_is_user_gesture(a))
            webkit_web_view_load_request(web, to);
        webkit_policy_decision_ignore(d);
        return TRUE;
    }
    g_set_object(&going, to);
    // Reader's page has no frames: it is the page that goes.
    if (reader && !readerNext)
        leave(u);
    if (!isWeb(u) || !phone(u))
        return FALSE;
    WebKitWebsitePolicies *p =
        webkit_website_policies_new_with_policies("custom-user-agent", PHONE, "autoplay",
                                                  WEBKIT_AUTOPLAY_DENY, nullptr);
    webkit_policy_decision_use_with_policies(d, p);
    g_object_unref(p);
    return TRUE;
}

void Web::run(const Fields &f)
{
    const std::string &c = f[0];
    // The user moves it now.
    if (c == "scroll" || c == "glide" || c == "click" || c == "jump" || c == "end" || c == "open" || c == "back")
        backTo = 0;
    auto mine = [&] { return id && unsigned(num(f, 1)) == id; };
    if (c == "hello")
        hello(num(f, 2), num(f, 3), num(f, 4));
    else if (c == "open") {
        std::string u = str(f, 1);
        // Only the web: never a file the helper could read.
        if (isWeb(u.c_str())) {
            leave(u.c_str());
            webkit_web_view_load_uri(web, u.c_str());
        }
    } else if (c == "back" || c == "forward") {
        WebKitBackForwardList *l = webkit_web_view_get_back_forward_list(web);
        auto *i = c == "back" ? webkit_back_forward_list_get_back_item(l)
                              : webkit_back_forward_list_get_forward_item(l);
        if (i) {
            leave(webkit_back_forward_list_item_get_uri(i));
            webkit_web_view_go_to_back_forward_list_item(web, i);
        }
    } else if (c == "reload") {
        leave(webkit_web_view_get_uri(web));
        // After its process died it goes back to its place.
        backTo = std::exchange(diedAt, 0);
        webkit_web_view_reload(web);
    } else if (c == "reader")
        read(f);
    else if (c == "media") {
        std::string verb = str(f, 1);
        if (verb != "play" && verb != "seek" && verb != "full")
            verb = "file";
        eval("gh0st.media('" + verb + "'," + std::to_string(num(f, 2)) + ")", [this, verb](const char *s) {
            if (verb == "file")
                say({"clip", gh0st::pathField(cut(s, 4000))});
        });
    } else if (c == "save") {
        std::string u = str(f, 1);
        if (isWeb(u.c_str()))
            g_object_unref(webkit_web_view_download_uri(web, u.c_str()));
    } else if (c == "stop")
        webkit_web_view_stop_loading(web);
    else if (c == "move")
        pointer(num(f, 1), num(f, 2));
    else if (c == "click") {
        // It is for what the scrolls before it bring there.
        clickAt[0] = num(f, 1);
        clickAt[1] = num(f, 2);
        clickDue = moving;
        if (!moving)
            click(clickAt[0], clickAt[1]);
    }
    else if (c == "scroll" || c == "glide") {
        int dy = num(f, 2), late = goal - painted;
        // Held, it goes on as the page does. A tap's scroll is owed whole.
        if (c == "glide" && std::abs(late) >= most() && (late > 0) == (dy > 0))
            dy = 0;
        owedX += num(f, 1);
        owedY += dy;
        if (!scrolling)
            scrolling = g_timeout_add(
                8,
                +[](gpointer p) -> gboolean {
                    static_cast<Web *>(p)->scroll();
                    return G_SOURCE_REMOVE;
                },
                this);
    } else if (c == "end") {
        rest();
        if (close) {
            panY = num(f, 1) ? h * (WIDE - 1) : 0;
            where();
            again(view());
        }
        eval(num(f, 1) ? "scrollTo({top:document.scrollingElement.scrollHeight,behavior:'instant'})"
                         : "scrollTo({top:0,behavior:'instant'})");
    } else if (c == "jump" && f.size() > 1)
        jump(f[1], num(f, 2), num(f, 3));
    else if (c == "textsize") {
        textSize = std::clamp(num(f, 1), 50, 300) / 100.0;
        if (!desktop)
            webkit_web_view_set_zoom_level(web, textSize);
    } else if (c == "wrap") {
        wrap = num(f, 1);
        styles();
    } else if (c == "sites") {
        setSites(f);
    } else if (c == "look") {
        if (wide() > 1)
            zoomTo(str(f, 1) == "in", num(f, 2), num(f, 3), num(f, 4), num(f, 5));
    } else if (c == "phones") {
        phones = num(f, 1);
    } else if (c == "set" && mine()) {
        typed += str(f, 4);
        if (num(f, 3) || typed.size() > VALUE_MAX)
            return;
        queue("set\t" + std::to_string(num(f, 2)) + "\t" + typed);
        typed.clear();
    } else if (c == "go" && mine()) {
        // After every text before it: the page has them all by the poll
        // that follows.
        queue("go\t0\t");
    } else if ((c == "next" || c == "prev") && mine())
        queue(c + "\t0\t");
    else if (c == "done" && mine()) {
        queue("done\t0\t");
        id++;
    } else if (c == "key")
        key(str(f, 1));
    else if (c == "front")
        wpe_view_set_visible(view(), front = num(f, 1));
    else if (c == "tab")
        turn(num(f, 1), num(f, 2), num(f, 3), str(f, 4));
    else if (c == "shut")
        shut(num(f, 1));
    else if (c == "sleep") {
        keep(num(f, 1));
        quit = true;
    } else if (c == "quit")
        quit = true;
    else
        runAsk(f);
}

bool Web::hear()
{
    Fields f;
    while (!quit && link.recv(f))
        if (!f.empty())
            run(f);
    return !quit && !link.closed();
}

} // namespace webd
