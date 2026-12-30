#include "web.h"

#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <utility>

#include <glib/gstdio.h>

namespace webd {

// A fresh view with no page in it. Its web process starts with the first
// one, and ends with the view: that gives a page's memory back.
void Web::show(bool isPrivate)
{
    if (isPrivate && !secret) {
        secret = webkit_network_session_new_ephemeral();
        webkit_network_session_set_itp_enabled(secret, TRUE);
        watchDownloads(secret);
    }
    tabPrivate = isPrivate;
    WebKitWebsitePolicies *p =
        webkit_website_policies_new_with_policies("autoplay", WEBKIT_AUTOPLAY_DENY, nullptr);
    web = WEBKIT_WEB_VIEW(g_object_new(WEBKIT_TYPE_WEB_VIEW, "display", screen, "web-context", ctx,
                                       "network-session", isPrivate ? secret : net, "settings", settings,
                                       "user-content-manager", content, "website-policies", p, nullptr));
    g_object_unref(p);
    desktop = close = false;
    panX = panY = 0;
    fresh = true;
    pageY = backTo = 0;
    webkit_web_view_set_zoom_level(web, textSize);
    size();
    wpe_view_set_visible(view(), front);
    watch();
}

void Web::drop()
{
    endField(false);
    dropAsks();
    if (scrolling)
        g_source_remove(std::exchange(scrolling, 0));
    owedX = owedY = 0;
    g_signal_handlers_disconnect_by_data(webkit_web_view_get_find_controller(web), this);
    g_signal_handlers_disconnect_by_data(web, this);
    // Scripts still asked something answer with an error, and let go.
    webkit_web_view_terminate_web_process(web);
    g_clear_object(&web);
}

std::string Web::stateFile(unsigned t) const { return dir + "/tabs/" + std::to_string(t); }

// The page's history and what was typed on it, after a line with how far
// down it is: WebKit keeps that for the pages before it alone.
void Web::keep(unsigned t)
{
    if (!t || !webkit_web_view_get_uri(web))
        return;
    WebKitWebViewSessionState *s = webkit_web_view_get_session_state(web);
    GBytes *b = webkit_web_view_session_state_serialize(s);
    webkit_web_view_session_state_unref(s);
    if (!b)
        return;
    gsize n = 0;
    auto *p = static_cast<const char *>(g_bytes_get_data(b, &n));
    std::string all = std::to_string(std::max(pageY, backTo)) + "\n" + std::string(p, n);
    g_bytes_unref(b);
    if (tabPrivate || dir.empty()) {
        kept[t] = std::move(all);
        return;
    }
    g_mkdir_with_parents((dir + "/tabs").c_str(), 0700);
    g_autoptr(GError) e = nullptr;
    if (!g_file_set_contents_full(stateFile(t).c_str(), all.data(), gssize(all.size()),
                                  G_FILE_SET_CONTENTS_CONSISTENT, 0600, &e))
        fprintf(stderr, "gh0st-webd: a tab: %s\n", e->message);
}

// False when nothing was kept of it, or it is of another site.
bool Web::restore(unsigned t, const std::string &url)
{
    std::string all;
    if (auto n = kept.extract(t)) {
        all = std::move(n.mapped());
    } else if (!dir.empty() && !tabPrivate) {
        g_autofree char *p = nullptr;
        gsize n = 0;
        if (g_file_get_contents(stateFile(t).c_str(), &p, &n, nullptr))
            all.assign(p, n);
    }
    size_t line = all.find('\n');
    if (line == std::string::npos)
        return false;
    GBytes *b = g_bytes_new(all.data() + line + 1, all.size() - line - 1);
    WebKitWebViewSessionState *s = webkit_web_view_session_state_new(b);
    g_bytes_unref(b);
    if (!s)
        return false;
    webkit_web_view_restore_session_state(web, s);
    webkit_web_view_session_state_unref(s);
    WebKitBackForwardListItem *i =
        webkit_back_forward_list_get_current_item(webkit_web_view_get_back_forward_list(web));
    if (!i || hostOf(webkit_back_forward_list_item_get_uri(i)) != hostOf(url.c_str()))
        return false;
    webkit_web_view_go_to_back_forward_list_item(web, i);
    backTo = std::clamp(atoi(all.c_str()), 0, 1000000);
    return true;
}

void Web::shut(unsigned t)
{
    kept.erase(t);
    if (!dir.empty())
        g_unlink(stateFile(t).c_str());
    if (t == tab) {
        drop();
        show(false);
        tab = 0;
    }
    // The last private tab takes its cookies with it.
    privates.erase(t);
    if (privates.empty())
        g_clear_object(&secret);
}

void Web::turn(unsigned from, unsigned to, bool isPrivate, const std::string &url)
{
    if (webkit_web_view_get_uri(web) || isPrivate != tabPrivate) {
        keep(from);
        drop();
        show(isPrivate);
    }
    tab = to;
    leave(url.c_str());
    if (isPrivate)
        privates.insert(to);
    if (!url.empty() && !restore(to, url) && isWeb(url.c_str()))
        webkit_web_view_load_uri(web, url.c_str());
}

} // namespace webd
