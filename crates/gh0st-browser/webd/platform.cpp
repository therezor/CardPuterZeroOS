#include "platform.h"

namespace webd {
namespace {

std::function<void(const Frame &)> onFrame;
gint64 gap = 0;

struct View {
    WPEView parent;
    // Shown, kept until the next so it can be drawn again.
    WPEBuffer *held;
    // Painted, and not yet reported as shown.
    WPEBuffer *next;
    gint64 shownAt;
    guint timer;
};
struct ViewClass {
    WPEViewClass parent;
};
G_DEFINE_TYPE(View, view, WPE_TYPE_VIEW)

void hand(WPEBuffer *b, bool again = false)
{
    GError *e = nullptr;
    GBytes *bytes = wpe_buffer_import_to_pixels(b, &e);
    if (!bytes) {
        g_clear_error(&e);
        return;
    }
    gsize len = 0;
    auto *px = static_cast<const uint32_t *>(g_bytes_get_data(bytes, &len));
    int w = wpe_buffer_get_width(b), h = wpe_buffer_get_height(b);
    if (px && w > 0 && h > 0 && len >= static_cast<gsize>(w) * h * 4)
        onFrame({px, w, h, static_cast<int>(len / h / 4), again});
}

// WebKit starts its next frame once this one is reported as shown, so
// this sets the pace.
gboolean shown(gpointer p)
{
    auto *v = static_cast<View *>(p);
    v->timer = 0;
    if (v->held) {
        wpe_view_buffer_released(WPE_VIEW(v), v->held);
        g_object_unref(v->held);
    }
    v->held = v->next;
    v->next = nullptr;
    v->shownAt = g_get_monotonic_time();
    wpe_view_buffer_rendered(WPE_VIEW(v), v->held);
    return G_SOURCE_REMOVE;
}

gboolean render(WPEView *view, WPEBuffer *b, const WPERectangle *, guint, GError **)
{
    auto *v = reinterpret_cast<View *>(view);
    hand(b);
    if (v->next) {
        wpe_view_buffer_released(view, v->next);
        g_object_unref(v->next);
    }
    v->next = WPE_BUFFER(g_object_ref(b));
    if (!v->timer) {
        gint64 wait = v->shownAt + gap - g_get_monotonic_time();
        v->timer = g_timeout_add(wait > 0 ? static_cast<guint>(wait / 1000) : 0, shown, v);
    }
    return TRUE;
}

void placed(WPEView *v, GParamSpec *, gpointer)
{
    WPEToplevel *t = wpe_view_get_toplevel(v);
    if (!t)
        return;
    int w = 0, h = 0;
    wpe_toplevel_get_size(t, &w, &h);
    if (w && h)
        wpe_view_resized(v, w, h);
    wpe_view_map(v);
    g_idle_add(
        +[](gpointer p) -> gboolean {
            wpe_view_focus_in(WPE_VIEW(p));
            return G_SOURCE_REMOVE;
        },
        v);
}

void view_init(View *v)
{
    g_signal_connect(v, "notify::toplevel", G_CALLBACK(placed), nullptr);
}

void view_dispose(GObject *o)
{
    auto *v = reinterpret_cast<View *>(o);
    if (v->timer)
        g_source_remove(v->timer);
    v->timer = 0;
    g_clear_object(&v->next);
    g_clear_object(&v->held);
    G_OBJECT_CLASS(view_parent_class)->dispose(o);
}

void view_class_init(ViewClass *k)
{
    WPE_VIEW_CLASS(k)->render_buffer = render;
    G_OBJECT_CLASS(k)->dispose = view_dispose;
}

struct Top {
    WPEToplevel parent;
};
struct TopClass {
    WPEToplevelClass parent;
};
G_DEFINE_TYPE(Top, top, WPE_TYPE_TOPLEVEL)

gboolean resize(WPEToplevel *t, int w, int h)
{
    wpe_toplevel_resized(t, w, h);
    wpe_toplevel_foreach_view(
        t,
        +[](WPEToplevel *t, WPEView *v, gpointer) -> gboolean {
            int w = 0, h = 0;
            wpe_toplevel_get_size(t, &w, &h);
            wpe_view_resized(v, w, h);
            return FALSE;
        },
        nullptr);
    return TRUE;
}

// The view has the whole screen as it is: only the state changes.
gboolean fullscreen(WPEToplevel *t, gboolean on)
{
    wpe_toplevel_state_changed(t, on ? WPE_TOPLEVEL_STATE_FULLSCREEN : WPE_TOPLEVEL_STATE_NONE);
    return TRUE;
}

void top_init(Top *) {}
void top_class_init(TopClass *k)
{
    WPE_TOPLEVEL_CLASS(k)->resize = resize;
    WPE_TOPLEVEL_CLASS(k)->set_fullscreen = fullscreen;
}

struct Display {
    WPEDisplay parent;
    WPEKeymap *keys;
};
struct DisplayClass {
    WPEDisplayClass parent;
};
G_DEFINE_TYPE(Display, display, WPE_TYPE_DISPLAY)

void display_init(Display *) {}

void display_class_init(DisplayClass *k)
{
    WPEDisplayClass *c = WPE_DISPLAY_CLASS(k);
    c->connect = [](WPEDisplay *, GError **) -> gboolean { return TRUE; };
    c->create_view = [](WPEDisplay *d) {
        return WPE_VIEW(g_object_new(view_get_type(), "display", d, nullptr));
    };
    c->create_toplevel = [](WPEDisplay *d, guint n) {
        return WPE_TOPLEVEL(g_object_new(top_get_type(), "display", d, "max-views", n, nullptr));
    };
    c->get_keymap = [](WPEDisplay *d) {
        auto *self = reinterpret_cast<Display *>(d);
        if (!self->keys)
            self->keys = wpe_keymap_xkb_new();
        return self->keys;
    };
}

} // namespace

WPEDisplay *display(std::function<void(const Frame &)> f, int fps)
{
    onFrame = std::move(f);
    gap = G_USEC_PER_SEC / fps;
    auto *d = WPE_DISPLAY(g_object_new(display_get_type(), nullptr));
    return wpe_display_connect(d, nullptr) ? d : nullptr;
}

void again(WPEView *view)
{
    auto *v = reinterpret_cast<View *>(view);
    if (WPEBuffer *b = v->next ? v->next : v->held)
        hand(b, true);
}

} // namespace webd
