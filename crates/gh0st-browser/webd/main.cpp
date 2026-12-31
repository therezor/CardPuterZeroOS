// gh0st-webd [DATA CACHE]: WebKit behind the Browser app. It paints a page
// into shared memory, turns the app's words into clicks, scrolls and typed
// text, and says what the page did. A page that crashes takes WebKit's own
// web process, never the app. docs/browser.md has the protocol.
#include "web.h"

#include <cstdio>
#include <cstdlib>

#include <fcntl.h>
#include <glib-unix.h>
#include <sys/prctl.h>
#include <sys/stat.h>
#include <unistd.h>

static int fdOf(const char *name)
{
    const char *v = getenv(name);
    int fd = v ? atoi(v) : -1;
    return fd > 2 ? fd : -1;
}

int main(int argc, char **argv)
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
    // Only code that runs a lot is compiled, and the heap is kept small: a
    // big site takes about what it does in the interpreter. As it comes, the
    // JIT costs 100 to 200 MB more.
    static const char *JS[][2] = {{"JSC_forceMiniVMMode", "1"},
                                  {"JSC_largeHeapSize", "8388608"},
                                  {"JSC_numberOfGCMarkers", "2"},
                                  {"JSC_numberOfBaselineCompilerThreads", "1"},
                                  {"JSC_numberOfDFGCompilerThreads", "1"},
                                  {"JSC_thresholdForJITAfterWarmUp", "4000"},
                                  {"JSC_thresholdForJITSoon", "1000"},
                                  {"JSC_thresholdForOptimizeAfterWarmUp", "20000"},
                                  {"JSC_thresholdForOptimizeAfterLongWarmUp", "20000"},
                                  {"JSC_thresholdForOptimizeSoon", "20000"},
                                  {"JSC_useFTLJIT", "0"}};
    for (auto &o : JS)
        g_setenv(o[0], o[1], FALSE);
    // Sites that offer sizes give one the CPU keeps up with, tall or wide.
    g_setenv("WEBKIT_GST_MAX_AVC1_RESOLUTION", "480P", FALSE);
    g_setenv("WEBKIT_GST_VIDEO_DECODING_LIMIT", "854x854@30", FALSE);

    // A page at work gets every core but the moment a key needs one.
    if (nice(5) < 0)
        perror("gh0st-webd: nice");
    // What a page leaves behind is for this user alone.
    umask(077);
    // Short of memory, the kernel takes a page before anything else.
    if (FILE *f = fopen("/proc/self/oom_score_adj", "w")) {
        fputs("800", f);
        fclose(f);
    }
    // What GStreamer found in its plugins is kept, or each page with a video
    // would look through them all again.
    if (argc > 2) {
        g_setenv("XDG_CACHE_HOME", argv[2], TRUE);
        g_autofree char *found = g_build_filename(argv[2], "gstreamer-1.0", nullptr);
        g_mkdir_with_parents(found, 0700);
    }
    const char *lib = getenv("GH0ST_WEB_LIB");
    if (!lib || !*lib)
        lib = "/usr/lib/gh0st-browser";
    // WebKit's processes load the stub libEGL too.
    g_setenv("LD_LIBRARY_PATH", lib, TRUE);
    webd::Web web(link, ring);
    if (!web.start(argc > 2 ? argv[1] : nullptr, argc > 2 ? argv[2] : nullptr, lib)) {
        fprintf(stderr, "gh0st-webd: no display\n");
        return 1;
    }
    struct Loop {
        GMainLoop *loop;
        webd::Web &web;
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
