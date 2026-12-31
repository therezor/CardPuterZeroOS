#include "web.h"

#include <algorithm>
#include <utility>

namespace webd {
namespace {

// Longer than any of these is not for this screen.
const size_t TEXT_MAX = 400;
const size_t ITEM_MAX = 120;
const guint ITEMS_MAX = 500;
const guint MATCHES_MAX = 999;
// This many dialogs in a row, and a page gets no more until it is used.
const int DIALOGS_MAX = 4;

} // namespace

void Web::ask(const char *kind, const std::string &host, const std::string &text,
              const std::string &value, Answer then)
{
    asks[++askId] = std::move(then);
    say({"ask", std::to_string(askId), kind, gh0st::pathField(host), gh0st::pathField(text),
         gh0st::pathField(value)});
}

// The page stands still until its dialog is closed, however long that is.
bool Web::dialog(WebKitScriptDialog *d)
{
    WebKitScriptDialogType t = webkit_script_dialog_get_dialog_type(d);
    bool leave = t == WEBKIT_SCRIPT_DIALOG_BEFORE_UNLOAD_CONFIRM;
    if (++dialogs > DIALOGS_MAX) {
        if (leave)
            webkit_script_dialog_confirm_set_confirmed(d, TRUE);
        // Closed while it is still being told of, the page waits for ever.
        g_idle_add(
            +[](gpointer p) -> gboolean {
                auto *d = static_cast<WebKitScriptDialog *>(p);
                webkit_script_dialog_close(d);
                webkit_script_dialog_unref(d);
                return G_SOURCE_REMOVE;
            },
            webkit_script_dialog_ref(d));
        return true;
    }
    const char *kind = t == WEBKIT_SCRIPT_DIALOG_ALERT     ? "alert"
                       : t == WEBKIT_SCRIPT_DIALOG_CONFIRM ? "confirm"
                       : t == WEBKIT_SCRIPT_DIALOG_PROMPT  ? "prompt"
                                                           : "leave";
    bool prompt = t == WEBKIT_SCRIPT_DIALOG_PROMPT, alert = t == WEBKIT_SCRIPT_DIALOG_ALERT;
    webkit_script_dialog_ref(d);
    ask(kind, hostOf(webkit_web_view_get_uri(web)), cut(webkit_script_dialog_get_message(d), TEXT_MAX),
        prompt ? cut(webkit_script_dialog_prompt_get_default_text(d), TEXT_MAX) : "",
        [d, prompt, alert](bool yes, const std::string &text, const std::string &) {
            if (prompt && yes)
                webkit_script_dialog_prompt_set_text(d, text.c_str());
            else if (!prompt && !alert)
                webkit_script_dialog_confirm_set_confirmed(d, yes);
            webkit_script_dialog_close(d);
            webkit_script_dialog_unref(d);
        });
    return true;
}

bool Web::login(WebKitAuthenticationRequest *r)
{
    switch (webkit_authentication_request_get_scheme(r)) {
    case WEBKIT_AUTHENTICATION_SCHEME_DEFAULT:
    case WEBKIT_AUTHENTICATION_SCHEME_HTTP_BASIC:
    case WEBKIT_AUTHENTICATION_SCHEME_HTTP_DIGEST:
    case WEBKIT_AUTHENTICATION_SCHEME_NTLM:
        break;
    default:
        return false;
    }
    WebKitSecurityOrigin *o = webkit_authentication_request_get_security_origin(r);
    bool safe = !g_strcmp0(webkit_security_origin_get_protocol(o), "https");
    webkit_security_origin_unref(o);
    g_object_ref(r);
    ask(webkit_authentication_request_is_retry(r) ? "again" : "login",
        cut(webkit_authentication_request_get_host(r), TEXT_MAX),
        cut(webkit_authentication_request_get_realm(r), TEXT_MAX), safe ? "https" : "",
        [r](bool yes, const std::string &name, const std::string &secret) {
            if (yes) {
                WebKitCredential *c = webkit_credential_new(name.c_str(), secret.c_str(),
                                                            WEBKIT_CREDENTIAL_PERSISTENCE_FOR_SESSION);
                webkit_authentication_request_authenticate(r, c);
                webkit_credential_free(c);
            } else {
                webkit_authentication_request_cancel(r);
            }
            g_object_unref(r);
        });
    return true;
}

bool Web::choice(WebKitOptionMenu *m)
{
    std::vector<guint> can;
    for (guint i = 0; i < webkit_option_menu_get_n_items(m) && can.size() < ITEMS_MAX; i++) {
        WebKitOptionMenuItem *o = webkit_option_menu_get_item(m, i);
        if (webkit_option_menu_item_is_enabled(o) && !webkit_option_menu_item_is_group_label(o))
            can.push_back(i);
    }
    if (can.empty())
        return false;
    unsigned id = ++askId;
    menus[id] = WEBKIT_OPTION_MENU(g_object_ref(m));
    say({"choice", std::to_string(id), std::to_string(can.size())});
    for (guint i : can) {
        WebKitOptionMenuItem *o = webkit_option_menu_get_item(m, i);
        say({"item", std::to_string(id), std::to_string(i),
             webkit_option_menu_item_is_selected(o) ? "1" : "0",
             gh0st::pathField(cut(webkit_option_menu_item_get_label(o), ITEM_MAX))});
    }
    g_signal_connect(m, "close", G_CALLBACK(+[](WebKitOptionMenu *m, gpointer p) {
                         auto *self = static_cast<Web *>(p);
                         auto i = std::find_if(self->menus.begin(), self->menus.end(),
                                               [m](auto &e) { return e.second == m; });
                         if (i == self->menus.end())
                             return;
                         self->say({"unpick", std::to_string(i->first)});
                         self->menus.erase(i);
                         g_object_unref(m);
                     }),
                     this);
    return true;
}

void Web::upload(WebKitFileChooserRequest *r)
{
    unsigned id = ++askId;
    uploads[id] = WEBKIT_FILE_CHOOSER_REQUEST(g_object_ref(r));
    Fields f{"upload", std::to_string(id),
             webkit_file_chooser_request_get_select_multiple(r) ? "1" : "0"};
    const char *const *types = webkit_file_chooser_request_get_mime_types(r);
    for (; types && *types && f.size() < 20; types++)
        f.push_back(gh0st::pathField(cut(*types, ITEM_MAX)));
    say(f);
}

// Downloads. They go on whatever page is open.

void Web::watchDownloads(WebKitNetworkSession *s)
{
    g_signal_connect(
        s, "download-started", G_CALLBACK(+[](WebKitNetworkSession *, WebKitDownload *d, gpointer p) {
            g_signal_connect(d, "decide-destination",
                             G_CALLBACK(+[](WebKitDownload *d, char *name, gpointer p) -> gboolean {
                                 static_cast<Web *>(p)->download(d, name);
                                 return TRUE;
                             }),
                             p);
        }),
        this);
}

// Asks before a byte is written: `yes` comes with the path to write to.
void Web::download(WebKitDownload *d, const char *name)
{
    WebKitURIResponse *r = webkit_download_get_response(d);
    guint64 size = r ? webkit_uri_response_get_content_length(r) : 0;
    g_object_ref(d);
    unsigned id = askId + 1;
    ask("save", hostOf(webkit_uri_request_get_uri(webkit_download_get_request(d))), cut(name, TEXT_MAX),
        std::to_string(size), [this, d, id](bool yes, const std::string &path, const std::string &) {
            if (!yes || path.empty() || path[0] != '/') {
                webkit_download_cancel(d);
                g_object_unref(d);
                return;
            }
            saves[id] = {d, 0};
            g_signal_connect(d, "notify::estimated-progress",
                             G_CALLBACK(+[](WebKitDownload *d, GParamSpec *, gpointer p) {
                                 auto *self = static_cast<Web *>(p);
                                 int part = int(webkit_download_get_estimated_progress(d) * 100);
                                 for (auto &[id, s] : self->saves)
                                     if (s.d == d && part > s.part && part < 100) {
                                         s.part = part;
                                         self->say({"download", std::to_string(id), std::to_string(part)});
                                     }
                             }),
                             this);
            g_signal_connect(d, "failed", G_CALLBACK(+[](WebKitDownload *d, GError *, gpointer p) {
                                 static_cast<Web *>(p)->saved(d, "failed");
                             }),
                             this);
            // It says this after a failure too: the first one counts.
            g_signal_connect(d, "finished", G_CALLBACK(+[](WebKitDownload *d, gpointer p) {
                                 static_cast<Web *>(p)->saved(d, "done");
                             }),
                             this);
            webkit_download_set_destination(d, path.c_str());
        });
}

void Web::saved(WebKitDownload *d, const char *how)
{
    auto i = std::find_if(saves.begin(), saves.end(), [d](auto &e) { return e.second.d == d; });
    if (i == saves.end())
        return;
    say({"download", std::to_string(i->first), how});
    saves.erase(i);
    // It is still telling this.
    g_idle_add(
        +[](gpointer p) -> gboolean {
            g_object_unref(p);
            return G_SOURCE_REMOVE;
        },
        d);
}

// Find in page.

void Web::find(const std::string &text)
{
    WebKitFindController *c = webkit_web_view_get_find_controller(web);
    if (text.empty())
        return webkit_find_controller_search_finish(c);
    searches.push_back(true);
    webkit_find_controller_search(
        c, text.c_str(), WEBKIT_FIND_OPTIONS_CASE_INSENSITIVE | WEBKIT_FIND_OPTIONS_WRAP_AROUND, MATCHES_MAX);
}

void Web::findNext(bool on)
{
    WebKitFindController *c = webkit_web_view_get_find_controller(web);
    searches.push_back(false);
    if (on)
        webkit_find_controller_search_next(c);
    else
        webkit_find_controller_search_previous(c);
}

void Web::found(guint n)
{
    if (!searches.empty()) {
        if (searches.front())
            say({"found", std::to_string(std::min(n, MATCHES_MAX))});
        searches.pop_front();
    }
    // WebKit scrolls the page to a match, and the screen goes close to it.
    if (!n || wide() == 1)
        return;
    eval("gh0st.marked()", [this](const char *s) {
        double x, y, w, h, z = zoom();
        if (!s || sscanf(s, "%lf %lf %lf %lf", &x, &y, &w, &h) != 4)
            return;
        if (close)
            return look(x * z, y * z, (x + w) * z, (y + h) * z);
        double cx = (x + w / 2) * z, cy = (y + h / 2) * z;
        toScreen(cx, cy);
        zoomTo(true, int(cx), int(cy), int(cx) - w / WIDE / 2, int(cy) - h / WIDE / 2);
    });
}

void Web::watchAsks()
{
    g_signal_connect(web, "script-dialog",
                     G_CALLBACK(+[](WebKitWebView *, WebKitScriptDialog *d, gpointer p) -> gboolean {
                         return static_cast<Web *>(p)->dialog(d);
                     }),
                     this);
    g_signal_connect(web, "authenticate",
                     G_CALLBACK(+[](WebKitWebView *, WebKitAuthenticationRequest *r, gpointer p) -> gboolean {
                         return static_cast<Web *>(p)->login(r);
                     }),
                     this);
    g_signal_connect(web, "show-option-menu",
                     G_CALLBACK(+[](WebKitWebView *, WebKitOptionMenu *m, WebKitRectangle *, gpointer p)
                                    -> gboolean { return static_cast<Web *>(p)->choice(m); }),
                     this);
    g_signal_connect(web, "run-file-chooser",
                     G_CALLBACK(+[](WebKitWebView *, WebKitFileChooserRequest *r, gpointer p) -> gboolean {
                         static_cast<Web *>(p)->upload(r);
                         return TRUE;
                     }),
                     this);
    WebKitFindController *c = webkit_web_view_get_find_controller(web);
    g_signal_connect(c, "found-text", G_CALLBACK(+[](WebKitFindController *, guint n, gpointer p) {
                         static_cast<Web *>(p)->found(n);
                     }),
                     this);
    g_signal_connect(c, "failed-to-find-text", G_CALLBACK(+[](WebKitFindController *, gpointer p) {
                         static_cast<Web *>(p)->found(0);
                     }),
                     this);
}

bool Web::runAsk(const Fields &f)
{
    const std::string &c = f[0];
    unsigned id = num(f, 1);
    if (c == "answer") {
        auto n = asks.extract(id);
        if (n)
            n.mapped()(num(f, 2), str(f, 3), str(f, 4));
    } else if (c == "pick") {
        auto n = menus.extract(id);
        if (!n)
            return true;
        WebKitOptionMenu *m = n.mapped();
        if (f.size() > 2 && g_ascii_isdigit(f[2][0]))
            webkit_option_menu_activate_item(m, num(f, 2));
        webkit_option_menu_close(m);
        g_object_unref(m);
    } else if (c == "files") {
        auto n = uploads.extract(id);
        if (!n)
            return true;
        std::vector<std::string> paths;
        for (size_t i = 2; i < f.size(); i++)
            paths.push_back(str(f, i));
        std::vector<const char *> v;
        for (const std::string &p : paths)
            v.push_back(p.c_str());
        v.push_back(nullptr);
        if (paths.empty())
            webkit_file_chooser_request_cancel(n.mapped());
        else
            webkit_file_chooser_request_select_files(n.mapped(), v.data());
        g_object_unref(n.mapped());
    } else if (c == "cancel") {
        auto i = saves.find(id);
        if (i != saves.end())
            webkit_download_cancel(i->second.d);
    } else if (c == "find") {
        find(str(f, 1));
    } else if (c == "findnext") {
        findNext(num(f, 1));
    } else if (c == "link") {
        double x = num(f, 1), y = num(f, 2), z = zoom();
        toView(x, y);
        char js[80];
        snprintf(js, sizeof js, "gh0st.link(%.1f,%.1f)", x / z, y / z);
        eval(js, [this](const char *s) { say({"link", gh0st::pathField(cut(s, 2000))}); });
    } else {
        return false;
    }
    return true;
}

// The page is gone, and nobody is asked any more. Downloads go on.
void Web::dropAsks()
{
    for (auto &[id, then] : std::exchange(asks, {}))
        then(false, "", "");
    for (auto &[id, m] : std::exchange(menus, {})) {
        webkit_option_menu_close(m);
        g_object_unref(m);
    }
    for (auto &[id, r] : std::exchange(uploads, {})) {
        webkit_file_chooser_request_cancel(r);
        g_object_unref(r);
    }
    searches.clear();
}

} // namespace webd
