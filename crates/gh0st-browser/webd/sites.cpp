#include "web.h"

#include <utility>

namespace webd {
namespace {

GVariant *strings(const std::set<std::string> &all)
{
    GVariantBuilder b;
    g_variant_builder_init(&b, G_VARIANT_TYPE("as"));
    for (const std::string &s : all)
        g_variant_builder_add(&b, "s", s.c_str());
    return g_variant_builder_end(&b);
}

std::string file(const std::string &path)
{
    g_autofree char *p = nullptr;
    gsize n = 0;
    return g_file_get_contents(path.c_str(), &p, &n, nullptr) ? std::string(p, n) : std::string();
}

} // namespace

const char *const Web::LISTS[] = {"phone", "wide", "lite", "open"};

// The blocker goes into each web process as it starts.
void Web::blocker()
{
    webkit_web_context_set_web_process_extensions_directory(ctx, (lib + "/ext").c_str());
    g_signal_connect(ctx, "initialize-web-process-extensions", G_CALLBACK(+[](WebKitWebContext *c, gpointer p) {
                         auto *self = static_cast<Web *>(p);
                         webkit_web_context_set_web_process_extensions_initialization_user_data(
                             c, g_variant_new("(s@(asas))", (self->lib + "/ext/hosts.bin").c_str(),
                                              self->blocking()));
                     }),
                     this);
}

GVariant *Web::blocking()
{
    return g_variant_new("(@as@as)", strings(sites[OPEN]), strings(sites[LITE]));
}

void Web::setSites(const Fields &f)
{
    for (int l = 0; l < LIST_COUNT; l++)
        if (f.size() > 1 && f[1] == LISTS[l]) {
            sites[l].clear();
            for (size_t i = 2; i < f.size(); i++)
                sites[l].insert(str(f, i));
        }
    webkit_web_context_send_message_to_all_extensions(ctx, webkit_user_message_new("sites", blocking()));
}

bool Web::phone(const char *url) const
{
    std::string h = hostOf(url);
    return sites[PHONES].count(h) || (phones && !sites[WIDES].count(h));
}

// Gives a page what its site may have, and says whether the one before
// had something else. Without scripts of its own, page.js still runs.
bool Web::dress(const char *url)
{
    bool pictures = !sites[LITE].count(hostOf(url)), scripts = pictures && !reader;
    bool same = pictures == webkit_settings_get_auto_load_images(settings) &&
                scripts == webkit_settings_get_enable_javascript_markup(settings);
    webkit_settings_set_auto_load_images(settings, pictures);
    webkit_settings_set_enable_javascript_markup(settings, scripts);
    return !same;
}

// The app sends the view to `url`: its process starts with the right
// settings.
void Web::leave(const char *url)
{
    reader = readerNext = false;
    dress(url);
}

// A page is there. When it went by itself to a site that is given
// something else, its process started with the wrong settings, and it
// loads again: true. The answer to a form that was sent stays.
bool Web::arrived()
{
    const char *url = webkit_web_view_get_uri(web);
    if (!dress(url) || !going || g_strcmp0(webkit_uri_request_get_uri(going), url) != 0 ||
        g_strcmp0(webkit_uri_request_get_http_method(going), "GET") != 0)
        return false;
    webkit_web_view_reload(web);
    return true;
}

// The article of the page alone, in the app's colours.
void Web::read(const Fields &f)
{
    if (!num(f, 1)) {
        if (std::string u = webkit_web_view_get_uri(web); reader) {
            leave(u.c_str());
            webkit_web_view_load_uri(web, u.c_str());
        }
        return;
    }
    // Fields 2 to 6: dark, then the background, text, faint text and links.
    std::string look = num(f, 2) ? "{dark:true" : "{dark:false";
    static const char *const NAMES[] = {"bg", "fg", "dim", "link"};
    for (size_t i = 0; i < 4; i++) {
        std::string c = str(f, 3 + i);
        if (c.size() != 7 || c[0] != '#' || c.find_first_not_of("0123456789abcdef", 1) != std::string::npos)
            c = "#808080";
        look += std::string(",") + NAMES[i] + ":'" + c + "'";
    }
    std::string js = file(lib + "/Readability.js"), ours = file(lib + "/reader.js");
    if (js.empty() || ours.empty() || !webkit_web_view_get_uri(web))
        return say({"reader", "none"});
    std::string from = webkit_web_view_get_uri(web);
    eval("(()=>{const LOOK=" + look + "};" + js + "\n" + ours + "\n})()", [this, from](const char *html) {
        const char *now = webkit_web_view_get_uri(web);
        if (!now || from != now)
            return;
        if (!html || !*html)
            return say({"reader", "none"});
        reader = readerNext = true;
        dress(from.c_str());
        webkit_web_view_load_alternate_html(web, html, from.c_str(), from.c_str());
    });
}

} // namespace webd
