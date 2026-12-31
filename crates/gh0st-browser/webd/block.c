// Runs in WebKit's web process and stops a page's requests to ad and
// tracker servers. The list is filters/build.py's file, mapped: every page
// shares its half a megabyte, and nothing of it is read before a request
// needs it.
#include <fcntl.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

#include <libsoup/soup.h>
#include <wpe/webkit-web-process-extension.h>

struct head {
    char magic[8];
    guint32 rules, allowed;
};

static const struct head *list;
static const guint64 *rules, *allowed;
// Hosts with no blocking, and hosts whose web fonts stay away.
static char **off, **lite;

static void load(const char *path)
{
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    struct stat st;
    if (fd < 0)
        return;
    if (fstat(fd, &st) == 0 && st.st_size > (off_t)sizeof *list) {
        const struct head *h = mmap(NULL, st.st_size, PROT_READ, MAP_SHARED, fd, 0);
        if (h != MAP_FAILED && !memcmp(h->magic, "GH0STB1", 8) &&
            (guint64)st.st_size == sizeof *h + 8 * ((guint64)h->rules + h->allowed)) {
            list = h;
            rules = (const guint64 *)(h + 1);
            allowed = rules + h->rules;
        }
    }
    close(fd);
}

static const guint64 SEED = 0xcbf29ce484222325;

static guint64 add(guint64 h, const char *s, gsize n)
{
    for (; n; s++, n--)
        h = (h ^ (guchar)g_ascii_tolower(*s)) * 0x100000001b3;
    return h;
}

// Where `h` is or would be.
static gsize seek(const guint64 *v, gsize n, guint64 h)
{
    gsize a = 0, b = n;
    while (a < b) {
        gsize m = (a + b) / 2;
        if (v[m] < h)
            a = m + 1;
        else
            b = m;
    }
    return a;
}

static gboolean blocks(guint64 h, gboolean third)
{
    gsize i = seek(rules, list->rules, h & ~1ull);
    return i < list->rules && (rules[i] == (h & ~1ull) || (third && rules[i] == (h | 1)));
}

static gboolean excepts(guint64 h, gboolean third)
{
    (void)third;
    gsize i = seek(allowed, list->allowed, h);
    return i < list->allowed && allowed[i] == h;
}

// The host without its first name, or NULL when two would not be left.
static const char *up(const char *host)
{
    const char *dot = strchr(host, '.');
    return dot && strchr(dot + 1, '.') ? dot + 1 : NULL;
}

// Whether `test` says yes for the request's host, any it is under, or any
// place above its path on those.
static gboolean any(guint64 seed, const char *host, const char *path, gboolean third,
                    gboolean (*test)(guint64, gboolean))
{
    for (; host; host = up(host)) {
        guint64 h = add(seed, host, strlen(host));
        if (test(h, third))
            return TRUE;
        for (const char *p = path; *p;) {
            const char *end = strchr(p + 1, '/');
            gsize n = end ? (gsize)(end - p) : strlen(p);
            h = add(h, p, n);
            if (n > 1 && test(h, third))
                return TRUE;
            p += n;
        }
    }
    return FALSE;
}

static gboolean other_site(const char *a, const char *b)
{
    const char *x = soup_tld_get_base_domain(a, NULL), *y = soup_tld_get_base_domain(b, NULL);
    return strcmp(x ? x : a, y ? y : b) != 0;
}

static gboolean unwanted(const char *site, const char *host, const char *path)
{
    if (!list || !any(SEED, host, path, other_site(site, host), blocks))
        return FALSE;
    if (any(add(SEED, ">", 1), host, path, FALSE, excepts))
        return FALSE;
    for (const char *s = site; s; s = up(s))
        if (any(add(add(SEED, s, strlen(s)), ">", 1), host, path, FALSE, excepts))
            return FALSE;
    return TRUE;
}

static gboolean font(const char *path)
{
    const char *dot = strrchr(path, '.');
    static const char *const ENDS[] = {".woff2", ".woff", ".ttf", ".otf", NULL};
    return dot && g_strv_contains(ENDS, dot);
}

static gboolean request(WebKitWebPage *page, WebKitURIRequest *r, WebKitURIResponse *from, gpointer data)
{
    (void)data;
    const char *at = webkit_web_page_get_uri(page), *to = webkit_uri_request_get_uri(r);
    // The page itself, and where it is sent on to: the user went there.
    if (!at || !to || !strcmp(at, to) || (from && !g_strcmp0(webkit_uri_response_get_uri(from), at)))
        return FALSE;
    if (g_ascii_strncasecmp(to, "http", 4) != 0 && g_ascii_strncasecmp(to, "ws", 2) != 0)
        return FALSE;
    g_autoptr(GUri) a = g_uri_parse(at, SOUP_HTTP_URI_FLAGS, NULL);
    g_autoptr(GUri) b = g_uri_parse(to, SOUP_HTTP_URI_FLAGS, NULL);
    const char *site = a ? g_uri_get_host(a) : NULL, *host = b ? g_uri_get_host(b) : NULL;
    if (!site || !host)
        return FALSE;
    if (lite && g_strv_contains((const char *const *)lite, site) && font(g_uri_get_path(b)))
        return TRUE;
    if (!strcmp(site, host) || (off && g_strv_contains((const char *const *)off, site)))
        return FALSE;
    return unwanted(site, host, g_uri_get_path(b));
}

static void sites(GVariant *v)
{
    g_strfreev(off);
    g_strfreev(lite);
    g_variant_get(v, "(^as^as)", &off, &lite);
}

static void said(WebKitWebProcessExtension *x, WebKitUserMessage *m, gpointer data)
{
    (void)x;
    (void)data;
    GVariant *v = webkit_user_message_get_parameters(m);
    if (!strcmp(webkit_user_message_get_name(m), "sites") && v &&
        g_variant_is_of_type(v, G_VARIANT_TYPE("(asas)")))
        sites(v);
}

static void made(WebKitWebProcessExtension *x, WebKitWebPage *page, gpointer data)
{
    (void)x;
    (void)data;
    g_signal_connect(page, "send-request", G_CALLBACK(request), NULL);
}

G_MODULE_EXPORT void webkit_web_process_extension_initialize_with_user_data(WebKitWebProcessExtension *x,
                                                                            GVariant *data)
{
    g_autoptr(GVariant) both = NULL;
    const char *path;
    if (!data || !g_variant_is_of_type(data, G_VARIANT_TYPE("(s(asas))")))
        return;
    g_variant_get(data, "(&s@(asas))", &path, &both);
    load(path);
    sites(both);
    g_signal_connect(x, "page-created", G_CALLBACK(made), NULL);
    g_signal_connect(x, "user-message-received", G_CALLBACK(said), NULL);
}
