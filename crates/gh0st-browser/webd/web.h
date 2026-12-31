// The page, and everything it says and hears. web.cpp paints it, points
// at it and types into it, asks.cpp answers what it asks, and tabs.cpp
// keeps the pages that are not in front, and sites.cpp has what a site is given.
#pragma once

#include "link.h"
#include "platform.h"
#include "ring.h"

#include <algorithm>
#include <deque>
#include <functional>
#include <map>
#include <memory>
#include <set>
#include <string>
#include <vector>

#include <wpe/webkit.h>

namespace webd {

struct Unref {
    void operator()(gpointer p) const { g_object_unref(p); }
};
using Js = std::unique_ptr<JSCValue, Unref>;

using Fields = std::vector<std::string>;

int num(const Fields &f, size_t i);
std::string str(const Fields &f, size_t i);
// At most `max` bytes of a text, cut between characters.
std::string cut(const char *s, size_t max);
// The host in an address, as the app's address.rs has it.
std::string hostOf(const char *url);
bool isWeb(const char *url);

// A page is laid out this many screens wide and tall, as on a computer.
const int WIDE = 3;

class Web {
public:
    // What an ask is answered with: yes or no, a text and a password.
    using Answer = std::function<void(bool, const std::string &, const std::string &)>;

    Web(gh0st::Link &link, gh0st::Ring &ring) : link(link), ring(ring)
    {
    }

    // Pages keep their files in `data` and `cache`; with none, nowhere.
    // `lib` holds what this program ships with.
    bool start(const char *data, const char *cache, const char *lib);
    // False once the app is gone or said quit.
    bool hear();

private:
    void say(Fields f) { link.send(f); }
    void run(const Fields &f);
    void hello(int width, int height, int typingRoom);
    void frame(const webd::Frame &f);
    void size();
    void scroll();
    void push();
    void moved(const char *s);
    void overdue(bool on);
    void rest();
    // Half of the picture stays in sight, however late the page is.
    int most() const { return h * (close ? 1 : wide()) / 2; }
    int lead() const { return ahead ? std::clamp(goal - painted, -most(), most()) : 0; }
    void pointer(int x, int y);
    void click(int x, int y);
    void key(const std::string &name);
    void jump(const std::string &dir, int x, int y);
    void land(const char *s);
    // Runs in page.js's world. `then` gets its text, or null.
    void eval(const std::string &js, std::function<void(const char *)> then = {});
    void look(double x, double y, double x1, double y1);
    void zoomTo(bool in, int x, int y, int left, int top);
    void align(double x, double y);
    void where();
    void fill(bool on);
    void styles();
    void nav();
    void heard(JSCValue *m, WebKitScriptMessageReply *r);
    void field(JSCValue *m, WebKitScriptMessageReply *r);
    void value(const std::string &text, unsigned rev);
    void queue(std::string c);
    void answer();
    void endField(bool tell);
    void fail(GError *e);
    void watch();
    gboolean decide(WebKitPolicyDecision *d, WebKitPolicyDecisionType t);

    // asks.cpp
    void ask(const char *kind, const std::string &host, const std::string &text,
             const std::string &value, Answer then);
    void watchAsks();
    void watchDownloads(WebKitNetworkSession *s);
    bool dialog(WebKitScriptDialog *d);
    bool login(WebKitAuthenticationRequest *r);
    bool choice(WebKitOptionMenu *m);
    void upload(WebKitFileChooserRequest *r);
    void download(WebKitDownload *d, const char *name);
    void saved(WebKitDownload *d, const char *how);
    void find(const std::string &text);
    void findNext(bool on);
    void found(guint n);
    bool runAsk(const Fields &f);
    void dropAsks();

    // sites.cpp
    void blocker();
    GVariant *blocking();
    void setSites(const Fields &f);
    bool dress(const char *url);
    void leave(const char *url);
    bool arrived();
    void read(const Fields &f);

    // tabs.cpp
    void show(bool isPrivate);
    void drop();
    void keep(unsigned tab);
    bool restore(unsigned tab, const std::string &url);
    void shut(unsigned tab);
    void turn(unsigned from, unsigned to, bool isPrivate, const std::string &url);
    std::string stateFile(unsigned tab) const;

    // The view's pixels for a place on the screen, and the other way.
    void toView(double &x, double &y) const;
    void toScreen(double &x, double &y) const;
    int wide() const { return desktop && !full ? WIDE : 1; }
    int scale() const { return close ? 1 : wide(); }
    double zoom() const { return webkit_web_view_get_zoom_level(web); }
    WPEView *view() const { return webkit_web_view_get_wpe_view(web); }

    gh0st::Link &link;
    gh0st::Ring &ring;
    uint32_t slot = 0;
    WebKitWebView *web = nullptr;
    WPEDisplay *screen = nullptr;
    WebKitWebContext *ctx = nullptr;
    WebKitUserContentManager *content = nullptr;
    WebKitSettings *settings = nullptr;
    WebKitNetworkSession *net = nullptr;
    double textSize = 1;
    bool front = true;
    int w = 320, h = 170, room = 100;
    // A page shows its whole width, or a part of it `close`, one to one, from
    // panX and panY. A phone page is as wide as the screen.
    bool desktop = true, close = false, quit = false;
    int panX = 0, panY = 0;
    // Counts zooms: a late answer is for one that is over.
    unsigned zooms = 0;
    // A video fills the screen, and whether the page was close before.
    bool full = false, wasClose = false;
    // Text is no wider than the screen.
    bool wrap = true;
    double owedX = 0, owedY = 0;
    guint scrolling = 0;
    // The page takes one scroll at a time (`moving`), and `restX` and
    // `restY` wait for it. `goal` is where they all take it, `painted` where
    // the last picture is, both down the page in the view's pixels. Until
    // the page has caught up, the picture is moved on without it: `ahead`.
    bool moving = false, ahead = false;
    double restX = 0, restY = 0;
    int goal = 0, painted = 0, from = 0;
    // A click on what the scrolls bring there waits for them.
    int clickAt[2] = {0, 0};
    bool clickDue = false;
    // The last scroll left the page where it was: a part of it took it.
    bool still = false;
    guint late = 0;
    // Counts pages: a late answer is for one that is gone.
    unsigned pages = 0;
    int at[2] = {0, 0};
    // How far down the page is, how far it goes, and where a kept one has to
    // go back to.
    int pageY = 0, pageMax = 0, backTo = 0;
    // A jump's answer is still to come from the page.
    guint spotDue = 0;
    // A new page has painted nothing yet: the one before stays.
    bool fresh = true;
    // The open field: its number, what waits for it, and its open poll.
    unsigned id = 0;
    std::deque<std::string> waiting;
    WebKitScriptMessageReply *poll = nullptr;
    std::string typed;

    // Sites laid out as on a phone, ones as on a computer when the others
    // are `phones`, ones without pictures and scripts, and ones whose ads
    // aren't blocked.
    enum { PHONES, WIDES, LITE, OPEN, LIST_COUNT };
    static const char *const LISTS[];
    std::set<std::string> sites[LIST_COUNT];
    bool phones = false;
    bool phone(const char *url) const;
    std::string lib;
    // The page is an article on its own, or the next one will be.
    bool reader = false, readerNext = false;
    // The last request that asked to go somewhere, a page's or a frame's.
    WebKitURIRequest *going = nullptr;
    // How far down a page was when its process died.
    int diedAt = 0;
    // Processes the kernel had killed for memory when the page started.
    long killed = 0;

    unsigned askId = 0;
    // Dialogs since the last click or key: a page can't keep them coming.
    int dialogs = 0;
    std::map<unsigned, Answer> asks;
    std::map<unsigned, WebKitOptionMenu *> menus;
    std::map<unsigned, WebKitFileChooserRequest *> uploads;
    struct Save {
        WebKitDownload *d;
        int part;
    };
    std::map<unsigned, Save> saves;
    // Searches still to be answered, in turn: true for one whose number of
    // matches the app waits for.
    std::deque<bool> searches;

    std::string dir;
    unsigned tab = 0;
    bool tabPrivate = false;
    std::set<unsigned> privates;
    // Private tabs share this one, in memory only.
    WebKitNetworkSession *secret = nullptr;
    // What was kept of private tabs, or of any with no `dir`.
    std::map<unsigned, std::string> kept;
};

} // namespace webd
