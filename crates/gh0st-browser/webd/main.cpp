// gh0st-webd: WebKit behind the Browser app. It paints a page into shared
// memory, turns the app's words into clicks, scrolls and typed text, and
// says what the page did. A page that crashes takes WebKit's own web
// process, never the app. docs/browser.md has the protocol.
#include "link.h"
#include "platform.h"
#include "ring.h"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <memory>
#include <utility>
#include <string>
#include <vector>

#include <fcntl.h>
#include <glib-unix.h>
#include <unistd.h>
#include <sys/prctl.h>
#include <wpe/webkit.h>

namespace {

const char *VERSION = "1";
const char *WORLD = "gh0st";
const char PAGE_JS[] = {
#include "page_js.inc"
    , 0};

// The panel shows no more, and each frame costs CPU.
const int FPS = 30;
// A desktop page is laid out this many screens wide and tall.
const int WIDE = 3;
// How far past the screen a jump looks, in screen pixels.
const int REACH = 90;
// The longest a jump's answer waits for the picture it belongs to.
const int SPOT_MS = 200;
const int BLANK_MS = 500;
const size_t PART = 2000;
const size_t VALUE_MAX = 200000;

const char *PHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 "
                    "(KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1";
const char *COMPUTER = "Mozilla/5.0 (X11; Linux aarch64) AppleWebKit/605.1.15 (KHTML, like Gecko) "
                       "Version/26.0 Safari/605.1.15";

int fdOf(const char *name)
{
    const char *v = getenv(name);
    int fd = v ? atoi(v) : -1;
    return fd > 2 ? fd : -1;
}

long envInt(const char *name, long otherwise)
{
    const char *v = getenv(name);
    return v && *v ? atol(v) : otherwise;
}

int num(const std::vector<std::string> &f, size_t i)
{
    return i < f.size() ? atoi(f[i].c_str()) : 0;
}

std::string field(const std::vector<std::string> &f, size_t i)
{
    return i < f.size() ? gh0st::pathOf(f[i]) : std::string();
}

uint16_t rgb565(uint32_t p)
{
    return ((p >> 8) & 0xf800) | ((p >> 5) & 0x07e0) | ((p >> 3) & 0x001f);
}

struct Unref {
    void operator()(gpointer p) const { g_object_unref(p); }
};
using Js = std::unique_ptr<JSCValue, Unref>;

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

// One colour all over.
bool blank(const webd::Frame &f)
{
    for (int y = 0; y < f.h; y++) {
        const uint32_t *row = f.px + size_t(y) * f.stride;
        for (int x = 0; x < f.w; x++)
            if (row[x] != f.px[0])
                return false;
    }
    return true;
}

class Web {
public:
    Web(gh0st::Link &link, gh0st::Ring &ring) : link(link), ring(ring) {}

    bool start();
    // False once the app is gone or said quit.
    bool hear();

private:
    void say(std::vector<std::string> f) { link.send(f); }
    void run(const std::vector<std::string> &f);
    void hello(int width, int height, int typingRoom);
    void frame(const webd::Frame &f);
    void size();
    void scroll();
    void pointer(int x, int y);
    void click(int x, int y);
    void key(const std::string &name);
    void jump(const std::string &dir, int x, int y);
    void sendSpot();
    void script(const std::string &js);
    void nav();
    void heard(JSCValue *m, WebKitScriptMessageReply *r);
    void field(JSCValue *m, WebKitScriptMessageReply *r);
    void value(const std::string &text, unsigned rev);
    void queue(std::string c);
    void answer();
    void endField(bool tell);
    void fail(GError *e);

    // The view's pixels for a place on the screen, and the other way.
    void toView(double &x, double &y) const;
    void toScreen(double &x, double &y) const;
    int scale() const { return desktop && !close ? WIDE : 1; }
    double zoom() const { return webkit_web_view_get_zoom_level(web); }
    WPEView *view() const { return webkit_web_view_get_wpe_view(web); }

    gh0st::Link &link;
    gh0st::Ring &ring;
    uint32_t slot = 0;
    WebKitWebView *web = nullptr;
    WebKitSettings *settings = nullptr;
    int w = 320, h = 170, room = 100;
    bool desktop = false, close = false, quit = false;
    // Where a desktop page is looked at one to one.
    int panX = 0, panY = 0;
    double owedX = 0, owedY = 0;
    guint scrolling = 0;
    int at[2] = {0, 0};
    // A jump's answer, waiting for the page's next picture.
    std::vector<std::string> spot;
    guint spotDue = 0;
    // A new page has painted nothing yet: the one before stays.
    bool fresh = true;
    // The open field: its number, what waits for it, and its open poll.
    unsigned id = 0;
    std::deque<std::string> waiting;
    WebKitScriptMessageReply *poll = nullptr;
    std::string typed;
};

void Web::toView(double &x, double &y) const
{
    if (!desktop)
        return;
    if (close) {
        x += panX;
        y += panY;
    } else {
        x *= WIDE;
        y *= WIDE;
    }
}

void Web::toScreen(double &x, double &y) const
{
    if (!desktop)
        return;
    if (close) {
        x -= panX;
        y -= panY;
    } else {
        x /= WIDE;
        y /= WIDE;
    }
}

void Web::frame(const webd::Frame &f)
{
    int k = scale();
    int ox = desktop && close ? std::clamp(panX, 0, std::max(0, f.w - w)) : 0;
    int oy = desktop && close ? std::clamp(panY, 0, std::max(0, f.h - h)) : 0;
    if (f.w < ox + w * k || f.h < oy + h * k)
        return; // Painted before the size changed.
    if (fresh) {
        if (blank(f))
            return;
        fresh = false;
    }
    slot = (slot + 1) % ring.slots();
    uint32_t seq = ring.write(slot, w, h, [&](uint16_t *out) {
        for (int y = 0; y < h; y++) {
            const uint32_t *row = f.px + size_t(oy + y * k) * f.stride + ox;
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
    sendSpot();
}

void Web::size()
{
    int k = desktop ? WIDE : 1;
    wpe_toplevel_resize(wpe_view_get_toplevel(view()), w * k, h * k);
}

guint32 stamp() { return static_cast<guint32>(g_get_monotonic_time() / 1000); }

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
    if (desktop && close) {
        // Around the part of the page on the screen first.
        int nx = std::clamp(panX + int(dx), 0, w * (WIDE - 1));
        int ny = std::clamp(panY + int(dy), 0, h * (WIDE - 1));
        dx -= nx - panX;
        dy -= ny - panY;
        if (nx != panX || ny != panY) {
            panX = nx;
            panY = ny;
            webd::again(view());
        }
    } else {
        dx *= scale();
        dy *= scale();
    }
    if (dx == 0 && dy == 0)
        return;
    double x = at[0], y = at[1];
    toView(x, y);
    WPEEvent *e = wpe_event_scroll_new(view(), WPE_INPUT_SOURCE_MOUSE, stamp(), WPEModifiers(0), -dx,
                                       -dy, TRUE, FALSE, x, y);
    wpe_view_event(view(), e);
    wpe_event_unref(e);
}

void Web::key(const std::string &name)
{
    struct Known {
        const char *name;
        guint sym, code;
    };
    static const Known KEYS[] = {
        {"Return", 0xff0d, 36},  {"Up", 0xff52, 111},   {"Down", 0xff54, 116},
        {"Left", 0xff51, 113},   {"Right", 0xff53, 114}, {"Escape", 0xff1b, 9},
        {"BackSpace", 0xff08, 22}, {"Tab", 0xff09, 23}, {"space", 0x20, 65},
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

void Web::script(const std::string &js)
{
    webkit_web_view_evaluate_javascript(web, js.c_str(), js.size(), WORLD, nullptr, nullptr, nullptr,
                                        nullptr);
}

void Web::jump(const std::string &dir, int sx, int sy)
{
    if (dir != "left" && dir != "right" && dir != "up" && dir != "down")
        return say({"spot", "none"});
    double x = sx, y = sy, z = zoom();
    toView(x, y);
    char js[160];
    snprintf(js, sizeof js, "gh0st.jump('%s',%.1f,%.1f,%.1f)", dir.c_str(), x / z, y / z,
             REACH * scale() / z);
    webkit_web_view_evaluate_javascript(
        web, js, -1, WORLD, nullptr, nullptr,
        +[](GObject *o, GAsyncResult *r, gpointer p) {
            auto *self = static_cast<Web *>(p);
            GError *e = nullptr;
            Js v(webkit_web_view_evaluate_javascript_finish(WEBKIT_WEB_VIEW(o), r, &e));
            char kind[16];
            double x, y, w, h, moved = 0;
            g_autofree char *s = v ? jsc_value_to_string(v.get()) : nullptr;
            if (!s || sscanf(s, "%15s %lf %lf %lf %lf %lf", kind, &x, &y, &w, &h, &moved) < 5) {
                g_clear_error(&e);
                return self->say({"spot", "none"});
            }
            double z = self->zoom(), x1 = (x + w) * z, y1 = (y + h) * z;
            x *= z;
            y *= z;
            if (self->desktop && self->close) {
                // Bring it onto the part of the page on the screen.
                double cx = (x + x1) / 2, cy = (y + y1) / 2;
                if (cx < self->panX + 16 || cx > self->panX + self->w - 16)
                    self->panX = std::clamp(int(cx) - self->w / 2, 0, self->w * (WIDE - 1));
                if (cy < self->panY + 16 || cy > self->panY + self->h - 16)
                    self->panY = std::clamp(int(cy) - self->h / 2, 0, self->h * (WIDE - 1));
                webd::again(self->view());
            }
            self->toScreen(x, y);
            self->toScreen(x1, y1);
            auto n = [](double d) { return std::to_string(int(std::lround(d))); };
            self->spot = {"spot", kind, n(x), n(y), n(x1 - x), n(y1 - y)};
            // The page moved to show it: the ring waits for that picture.
            if (moved == 0)
                self->sendSpot();
            else
                self->spotDue = g_timeout_add(
                    SPOT_MS,
                    +[](gpointer p) -> gboolean {
                        static_cast<Web *>(p)->spotDue = 0;
                        static_cast<Web *>(p)->sendSpot();
                        return G_SOURCE_REMOVE;
                    },
                    self);
        },
        this);
}

void Web::sendSpot()
{
    if (spotDue)
        g_source_remove(std::exchange(spotDue, 0));
    if (!spot.empty())
        say(std::exchange(spot, {}));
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
        if (!desktop && at[1] > room - 20) {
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
        webd::again(view());
    }
    toScreen(x, y);
    toScreen(x1, y1);
    auto n = [](double d) { return std::to_string(int(std::lround(d))); };
    say({"field", std::to_string(id), prop(m, "kind"), n(number(m, "max")),
         prop(m, "more") == "true" ? "1" : "0", n(x), n(y), n(x1 - x), n(y1 - y),
         gh0st::pathField(prop(m, "label")), gh0st::pathField(prop(m, "hint"))});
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
    } else if (t == "at") {
        int y = 0, max = 0;
        if (sscanf(prop(m, "at").c_str(), "%d %d", &y, &max) == 2)
            say({"at", std::to_string(y), std::to_string(max)});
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

// WebKit's features by name: drawing is on the CPU, and what the device
// has no use for stays off.
void features(WebKitSettings *s)
{
    static const char *OFF[] = {"HardwareAcceleration", "AcceleratedCompositing",
                                "CanvasUsesAcceleratedDrawing", "AcceleratedDrawing"};
    WebKitFeatureList *all = webkit_settings_get_all_features();
    for (gsize i = 0; i < webkit_feature_list_get_length(all); i++) {
        WebKitFeature *f = webkit_feature_list_get(all, i);
        for (const char *off : OFF)
            if (!strcmp(webkit_feature_get_identifier(f), off))
                webkit_settings_set_feature_enabled(s, f, FALSE);
    }
    webkit_feature_list_unref(all);
    webkit_settings_set_enable_page_cache(s, FALSE);
    webkit_settings_set_enable_webgl(s, FALSE);
    webkit_settings_set_enable_webaudio(s, FALSE);
    webkit_settings_set_enable_media(s, FALSE);
    webkit_settings_set_enable_webrtc(s, FALSE);
    webkit_settings_set_enable_smooth_scrolling(s, FALSE);
    webkit_settings_set_enable_developer_extras(s, FALSE);
    webkit_settings_set_javascript_can_open_windows_automatically(s, FALSE);
    webkit_settings_set_user_agent(s, PHONE);
}

bool Web::start()
{
    WPEDisplay *d = webd::display([this](const webd::Frame &f) { frame(f); }, FPS);
    if (!d)
        return false;
    // Animations a site can leave out, it should.
    GVariant *still = g_variant_new_boolean(TRUE);
    wpe_settings_set_value(wpe_display_get_settings(d), WPE_SETTING_REDUCED_MOTION, still,
                           WPE_SETTINGS_SOURCE_APPLICATION, nullptr);

    WebKitMemoryPressureSettings *mp = webkit_memory_pressure_settings_new();
    webkit_memory_pressure_settings_set_memory_limit(mp, envInt("GH0ST_WEB_LIMIT", 160));
    webkit_memory_pressure_settings_set_kill_threshold(mp, 0);
    webkit_memory_pressure_settings_set_strict_threshold(mp, 0.7);
    webkit_memory_pressure_settings_set_conservative_threshold(mp, 0.45);
    webkit_network_session_set_memory_pressure_settings(mp);
    auto *ctx = WEBKIT_WEB_CONTEXT(
        g_object_new(WEBKIT_TYPE_WEB_CONTEXT, "memory-pressure-settings", mp, nullptr));
    webkit_memory_pressure_settings_free(mp);
    webkit_web_context_set_cache_model(ctx, WEBKIT_CACHE_MODEL_DOCUMENT_VIEWER);

    WebKitNetworkSession *net;
    const char *dir = getenv("GH0ST_WEB_DATA"), *cache = getenv("GH0ST_WEB_CACHE");
    if (dir && *dir && cache && *cache) {
        net = webkit_network_session_new(dir, cache);
        g_autofree char *jar = g_build_filename(dir, "cookies.sqlite", nullptr);
        webkit_cookie_manager_set_persistent_storage(webkit_network_session_get_cookie_manager(net),
                                                     jar, WEBKIT_COOKIE_PERSISTENT_STORAGE_SQLITE);
    } else {
        net = webkit_network_session_new_ephemeral();
    }
    webkit_network_session_set_itp_enabled(net, TRUE);

    WebKitUserContentManager *content = webkit_user_content_manager_new();
    WebKitUserScript *js = webkit_user_script_new_for_world(
        PAGE_JS, WEBKIT_USER_CONTENT_INJECT_ALL_FRAMES, WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START,
        WORLD, nullptr, nullptr);
    webkit_user_content_manager_add_script(content, js);
    webkit_user_script_unref(js);
    // The app draws where the page is. WebKit's bars fade for seconds, a
    // frame at a time.
    WebKitUserStyleSheet *css = webkit_user_style_sheet_new(
        "*{scrollbar-width:none!important}", WEBKIT_USER_CONTENT_INJECT_ALL_FRAMES,
        WEBKIT_USER_STYLE_LEVEL_USER, nullptr, nullptr);
    webkit_user_content_manager_add_style_sheet(content, css);
    webkit_user_style_sheet_unref(css);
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
    web = WEBKIT_WEB_VIEW(g_object_new(WEBKIT_TYPE_WEB_VIEW, "display", d, "web-context", ctx,
                                       "network-session", net, "settings", settings,
                                       "user-content-manager", content, nullptr));
    size();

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
                         if (e == WEBKIT_LOAD_COMMITTED) {
                             self->endField(true);
                             self->fresh = true;
                             if (self->desktop && self->close) {
                                 self->close = false;
                                 self->panX = self->panY = 0;
                             }
                             const char *u = webkit_web_view_get_uri(v);
                             GTlsCertificateFlags bad = GTlsCertificateFlags(0);
                             bool ok = webkit_web_view_get_tls_info(v, nullptr, &bad) && !bad;
                             bool https = u && g_str_has_prefix(u, "https:");
                             self->say({"secure", ok && https ? "1" : "0"});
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
                                             webd::again(self->view());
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
                         self->say({"crashed", r == WEBKIT_WEB_PROCESS_EXCEEDED_MEMORY_LIMIT ? "1" : "0"});
                     }),
                     this);
    // A link to a new window opens here: there is one page.
    g_signal_connect(web, "decide-policy",
                     G_CALLBACK(+[](WebKitWebView *v, WebKitPolicyDecision *d, WebKitPolicyDecisionType t,
                                    gpointer) -> gboolean {
                         if (t != WEBKIT_POLICY_DECISION_TYPE_NEW_WINDOW_ACTION)
                             return FALSE;
                         WebKitNavigationAction *a = webkit_navigation_policy_decision_get_navigation_action(
                             WEBKIT_NAVIGATION_POLICY_DECISION(d));
                         if (webkit_navigation_action_is_user_gesture(a))
                             webkit_web_view_load_request(v, webkit_navigation_action_get_request(a));
                         webkit_policy_decision_ignore(d);
                         return TRUE;
                     }),
                     nullptr);
    // Location, camera, notices: no site gets them.
    g_signal_connect(web, "permission-request",
                     G_CALLBACK(+[](WebKitWebView *, WebKitPermissionRequest *r, gpointer) -> gboolean {
                         webkit_permission_request_deny(r);
                         return TRUE;
                     }),
                     nullptr);
    return true;
}

void Web::run(const std::vector<std::string> &f)
{
    const std::string &c = f[0];
    auto mine = [&] { return id && unsigned(num(f, 1)) == id; };
    if (c == "hello")
        hello(num(f, 2), num(f, 3), num(f, 4));
    else if (c == "open") {
        std::string u = ::field(f, 1);
        // Only the web: never a file the helper could read.
        if (g_ascii_strncasecmp(u.c_str(), "http://", 7) == 0 ||
            g_ascii_strncasecmp(u.c_str(), "https://", 8) == 0)
            webkit_web_view_load_uri(web, u.c_str());
    } else if (c == "back")
        webkit_web_view_go_back(web);
    else if (c == "forward")
        webkit_web_view_go_forward(web);
    else if (c == "reload")
        webkit_web_view_reload(web);
    else if (c == "stop")
        webkit_web_view_stop_loading(web);
    else if (c == "move")
        pointer(num(f, 1), num(f, 2));
    else if (c == "click")
        click(num(f, 1), num(f, 2));
    else if (c == "scroll") {
        owedX += num(f, 1);
        owedY += num(f, 2);
        if (!scrolling)
            scrolling = g_timeout_add(
                8,
                +[](gpointer p) -> gboolean {
                    static_cast<Web *>(p)->scroll();
                    return G_SOURCE_REMOVE;
                },
                this);
    } else if (c == "end")
        script(num(f, 1) ? "scrollTo({top:document.scrollingElement.scrollHeight,behavior:'instant'})"
                         : "scrollTo({top:0,behavior:'instant'})");
    else if (c == "jump" && f.size() > 1)
        jump(f[1], num(f, 2), num(f, 3));
    else if (c == "textsize")
        webkit_web_view_set_zoom_level(web, std::clamp(num(f, 1), 50, 300) / 100.0);
    else if (c == "desktop") {
        desktop = num(f, 1);
        close = false;
        panX = panY = 0;
        webkit_settings_set_user_agent(settings, desktop ? COMPUTER : PHONE);
        size();
        if (webkit_web_view_get_uri(web))
            webkit_web_view_reload(web);
    } else if (c == "look" && desktop && f.size() > 1) {
        bool in = f[1] == "in";
        if (in && !close) {
            panX = std::clamp(num(f, 2) * WIDE - w / 2, 0, w * (WIDE - 1));
            panY = std::clamp(num(f, 3) * WIDE - h / 2, 0, h * (WIDE - 1));
        }
        close = in;
        webd::again(view());
    } else if (c == "set" && mine()) {
        typed += ::field(f, 4);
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
        key(::field(f, 1));
    else if (c == "front")
        wpe_view_set_visible(view(), num(f, 1));
    else if (c == "quit")
        quit = true;
}

bool Web::hear()
{
    std::vector<std::string> f;
    while (!quit && link.recv(f))
        if (!f.empty())
            run(f);
    return !quit && !link.closed();
}

} // namespace

int main()
{
    prctl(PR_SET_PDEATHSIG, SIGTERM);
    int lfd = fdOf("GH0ST_WEBD_FD"), rfd = fdOf("GH0ST_WEBD_RING");
    gh0st::Ring ring;
    if (lfd < 0 || rfd < 0 || !ring.open(rfd) || ring.slots() < 2) {
        fprintf(stderr, "gh0st-webd: the Browser app starts this\n");
        return 2;
    }
    gh0st::Link link(lfd);
    // WebKit's own processes get neither.
    fcntl(lfd, F_SETFD, FD_CLOEXEC);
    g_unsetenv("GH0ST_WEBD_FD");
    g_unsetenv("GH0ST_WEBD_RING");
    // JavaScript runs in its interpreter: the compilers' memory costs more
    // here than their speed gives.
    if (!getenv("JSC_useJIT"))
        g_setenv("JSC_useJIT", "0", TRUE);

    Web web(link, ring);
    if (!web.start()) {
        fprintf(stderr, "gh0st-webd: no display\n");
        return 1;
    }
    struct Loop {
        GMainLoop *loop;
        Web &web;
    } l{g_main_loop_new(nullptr, FALSE), web};
    g_unix_fd_add(
        lfd, GIOCondition(G_IO_IN | G_IO_HUP | G_IO_ERR),
        +[](int, GIOCondition, gpointer p) -> gboolean {
            auto *l = static_cast<Loop *>(p);
            if (l->web.hear())
                return G_SOURCE_CONTINUE;
            g_main_loop_quit(l->loop);
            return G_SOURCE_REMOVE;
        },
        &l);
    g_main_loop_run(l.loop);
    // WebKit's processes end with their connection. Nothing here is worth
    // a slow teardown.
    fflush(nullptr);
    _exit(0);
}
