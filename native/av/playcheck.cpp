// A host check of the player: plays a file against the silent stub
// server, then pauses, seeks while paused, plays on and runs to the end.
// A second file, whose picture won't decode, must end in an error.
//   make playcheck O=out && out/playcheck in.mp4 [broken.mp4]
// With --more and the media corpus (crates/gh0st-media/mediad/corpus.sh),
// it also plays sound alone, sound whose channels change, a turned video,
// a loop, A to B and a step, refuses a 4K video, and in the media helper's
// build checks speed and subtitles:
//   out/playcheck --more CORPUS_DIR
// --play follows one file from FROM_MS, a line a second, to its end, and
// seeks to SEEK_MS ten seconds in:
//   out/playcheck --play FILE [FROM_MS [SEEK_MS]]
#include "player.h"

#include <chrono>
#include <string>
#include <vector>
#include <cstdio>
#include <cstdlib>
#include <fcntl.h>
#include <poll.h>
#include <thread>
#include <unistd.h>

using namespace gh0st;

namespace {

int wakeR = -1;
int pictures = 0;
Player::Status last;

// Runs the loop's side for `ms`: pictures counted, news kept.
void pump(Player &p, int ms)
{
    auto end = std::chrono::steady_clock::now() + std::chrono::milliseconds(ms);
    std::vector<uint16_t> px;
    while (std::chrono::steady_clock::now() < end) {
        pollfd f{wakeR, POLLIN, 0};
        poll(&f, 1, 20);
        char buf[64];
        while (read(wakeR, buf, sizeof buf) > 0) {
        }
        int w, h;
        if (p.picture(px, w, h))
            pictures++;
        Player::Status s;
        if (p.news(s))
            last = s;
    }
}

int fails = 0;
void check(bool ok, const char *what)
{
    printf("%s %s (pos %lld ms of %lld, %d pictures)\n", ok ? "ok  " : "FAIL", what,
           (long long)last.posMs, (long long)last.durMs, pictures);
    fails += !ok;
}

std::vector<uint16_t> shot;
int shotW = 0, shotH = 0;

// As pump, keeping the newest picture.
void watch(Player &p, int ms)
{
    auto end = std::chrono::steady_clock::now() + std::chrono::milliseconds(ms);
    std::vector<uint16_t> px;
    while (std::chrono::steady_clock::now() < end) {
        pollfd f{wakeR, POLLIN, 0};
        poll(&f, 1, 20);
        char buf[64];
        while (read(wakeR, buf, sizeof buf) > 0) {
        }
        int w, h;
        if (p.picture(px, w, h)) {
            pictures++;
            shot = px;
            shotW = w;
            shotH = h;
        }
        Player::Status s;
        if (p.news(s))
            last = s;
    }
}

#ifdef GH0ST_PLAYER_EXTRAS
// Near-white pixels in the lower third: where subtitles sit.
int bright()
{
    int n = 0;
    for (int y = shotH * 2 / 3; y < shotH; y++)
        for (int x = 0; x < shotW; x++) {
            uint16_t v = shot[size_t(y) * shotW + x];
            n += (v >> 11) > 28 && ((v >> 5) & 63) > 58 && (v & 31) > 28;
        }
    return n;
}
#endif

int more(const std::string &dir, int wakeW)
{
    Player p(wakeW);
    std::string why;
    auto open = [&](const char *name, Player::Options o) {
        last = Player::Status();
        pictures = 0;
        bool ok = p.open(dir + "/" + name, 320, 170, o, why);
        if (!ok)
            printf("open %s: %s\n", name, why.c_str());
        return ok;
    };
    Player::Options plain;
    if (open("song.mp3", plain)) {
        watch(p, 1500);
        check(!p.hasPicture() && pictures == 0 && last.posMs >= 1000, "sound alone keeps time");
        watch(p, 2500);
        check(last.ended, "sound alone ends");
    }
    if (open("layout.aac", plain)) {
        watch(p, 5000);
        check(last.ended && last.posMs > 3500 && last.error.empty(),
              "sound that turns from stereo to mono plays to its end");
    }
    // Damaged FLAC: a frame with no time, then a jump. The sound plays on
    // through it, with no silence for the gap and nothing thrown away, and
    // the position counts the sound played. Ahead holds about 5.6 s of
    // sound, back about 10.4 s.
    auto through = [&](const char *name, int least_ms, int most_ms, const char *what) {
        if (!open(name, plain))
            return;
        auto t0 = std::chrono::steady_clock::now();
        for (int i = 0; i < most_ms / 100 && !last.ended; i++)
            watch(p, 100);
        auto ms = std::chrono::duration_cast<std::chrono::milliseconds>(
                      std::chrono::steady_clock::now() - t0)
                      .count();
        printf("     %s ended after %lld ms\n", name, (long long)ms);
        check(last.ended && ms >= least_ms && std::llabs(last.posMs - ms) < 1000, what);
    };
    through("jump-ahead.flac", 5000, 6600, "a FLAC whose time jumps ahead plays through, no gap");
    through("jump-back.flac", 9500, 11400, "a FLAC whose time jumps back plays all of its sound");
    // Pieces with no header, out of order, the first from 6 s on: about
    // 7.2 s of sound, from the start, and on after a pause.
    auto ms_since = [](std::chrono::steady_clock::time_point t0) {
        return (long long)std::chrono::duration_cast<std::chrono::milliseconds>(
                   std::chrono::steady_clock::now() - t0)
            .count();
    };
    if (open("stitched.flac", plain)) {
        auto t0 = std::chrono::steady_clock::now();
        watch(p, 1500);
        check(last.posMs > 0 && !last.ended, "a FLAC that starts mid-song sounds at once");
        bool back = false;
        int64_t was = last.posMs, len = 0;
        for (int i = 0; i < 90 && !last.ended; i++) {
            watch(p, 100);
            back = back || last.posMs < was;
            was = last.posMs;
            if (i == 40)
                len = last.durMs;
        }
        long long ms = ms_since(t0);
        printf("     stitched.flac ended after %lld ms, length %lld ms at 5.5 s\n", ms,
               (long long)len);
        check(last.ended && ms >= 6500 && ms <= 8500, "it plays every piece once, in file order");
        check(!back && last.posMs >= 6400 && last.posMs <= 7600,
              "its position counts the sound played, never back");
        check(len >= 6000 && len <= 8500, "its length comes from the bytes played");
    }
    if (open("stitched.flac", plain)) {
        watch(p, 2500);
        p.seek(5000);
        auto t0 = std::chrono::steady_clock::now();
        for (int i = 0; i < 60 && !last.ended; i++)
            watch(p, 100);
        long long ms = ms_since(t0);
        printf("     a seek to 5 s ended after %lld ms\n", ms);
        check(last.ended && ms >= 1500 && ms <= 3200, "a seek in it goes by the bytes");
        p.pause(false);
        t0 = std::chrono::steady_clock::now();
        watch(p, 500);
        for (int i = 0; i < 90 && !last.ended; i++)
            watch(p, 100);
        ms = ms_since(t0);
        printf("     played again it ended after %lld ms\n", ms);
        check(last.ended && ms >= 6500 && ms <= 8500, "played again, it starts over");
    }
    Player::Options partway;
    partway.startMs = 3000;
    if (open("stitched.flac", partway)) {
        auto t0 = std::chrono::steady_clock::now();
        for (int i = 0; i < 90 && !last.ended; i++)
            watch(p, 100);
        long long ms = ms_since(t0);
        printf("     opened at 3 s it ended after %lld ms\n", ms);
        check(last.ended && ms >= 6500, "opened part way with nothing to go by, it starts over");
    }
    if (open("stitched.flac", plain)) {
        watch(p, 2000);
        p.pause(true);
        watch(p, 500);
        p.pause(false);
        auto t0 = std::chrono::steady_clock::now();
        for (int i = 0; i < 90 && !last.ended; i++)
            watch(p, 100);
        long long ms = ms_since(t0);
        printf("     after the pause it ended after %lld ms\n", ms);
        check(last.ended && ms >= 4500, "after a pause it plays on to its end");
    }
    // A good sound file still seeks where it is asked, at open and in play.
    for (const char *name : {"song.mp3", "song.flac", "lossless.m4a", "song.ogg", "song.opus"}) {
        Player::Options from;
        from.startMs = 1500;
        if (!open(name, from))
            continue;
        watch(p, 300);
        bool start = last.posMs >= 1400 && last.posMs <= 2200;
        p.seek(500);
        watch(p, 300);
        bool back = last.posMs >= 400 && last.posMs <= 1200 && !last.ended;
        check(start && back, (std::string(name) + " seeks where it is asked").c_str());
    }
    // The server gone after the open: the song still takes its time, so a
    // queue doesn't run through every song at once.
    Player::Options held;
    held.paused = true;
    if (open("song.mp3", held)) {
        setenv("GH0ST_STUB_SOUND", "off", 1);
        p.pause(false);
        auto t0 = std::chrono::steady_clock::now();
        for (int i = 0; i < 50 && !last.ended; i++)
            watch(p, 100);
        long long ms = ms_since(t0);
        printf("     with no server it ended after %lld ms\n", ms);
        check(last.ended && ms >= 2500, "with no sound server, sound alone keeps its pace");
    }
    unsetenv("GH0ST_STUB_SOUND");
    last = Player::Status();
    check(!p.open(dir + "/4k.mp4", 320, 170, plain, why) && why == "too big to play here",
          "a video past twice 1080p is refused");
    Player::Options turned;
    turned.orient = 6;
    if (open("rotated.mp4", turned)) {
        watch(p, 500);
        check(shotW == 126 && shotH == 170, "a video turned a quarter shows tall");
    }
    Player::Options loop;
    loop.loop = true;
    loop.silent = true;
    if (open("anim.gif", loop)) {
        watch(p, 2500);
        check(!last.ended && pictures > 24, "a moving picture goes round");
    }
    if (open("long.mp4", plain)) {
        p.repeat(1000, 2000);
        watch(p, 3500);
        check(last.posMs >= 1000 && last.posMs <= 2100 && !last.ended, "A to B plays over and over");
        p.repeat(0, 0);
        p.pause(true);
        watch(p, 300);
        int before = pictures;
        int64_t at = last.posMs;
        p.step();
        watch(p, 400);
        check(pictures == before + 1 && last.posMs > at && last.posMs < at + 100,
              "a step shows the next picture");
    }
#ifdef GH0ST_PLAYER_EXTRAS
    if (open("long.mp4", plain)) {
        watch(p, 300);
        p.speed(200);
        int64_t at = last.posMs;
        watch(p, 1500);
        check(last.posMs - at > 2400 && last.posMs - at < 3600, "twice the speed");
    }
    if (open("song.mp3", plain)) {
        watch(p, 300);
        p.speed(200);
        int64_t at = last.posMs;
        watch(p, 1000);
        check(last.posMs - at > 1400 && last.posMs - at < 2600, "sound alone at twice the speed");
    }
    Player::Options none;
    if (open("tracks.mkv", none)) {
        watch(p, 700);
        int without = bright();
        Player::Options subs;
        subs.subs = 0;
        open("tracks.mkv", subs);
        watch(p, 700);
        int with = bright();
        printf("     bright pixels: %d without, %d with\n", without, with);
        check(with > without + 20, "subtitles in the file show");
    }
    Player::Options side;
    side.subs = 0;
    if (open("sidecar.mp4", side)) {
        watch(p, 700);
        int with = bright();
        check(with > 20, "a .srt beside the file shows");
    }
#endif
    p.close();
    return fails ? 1 : 0;
}

} // namespace

// Where a file stops, and why: its end, an error, or neither in time.
int follow(const std::string &path, int64_t from, int64_t seekTo, int wakeW)
{
    Player p(wakeW);
    Player::Options o;
    o.startMs = from;
    std::string why;
    if (!p.open(path, 320, 170, o, why))
        return printf("open: %s\n", why.c_str()), 1;
    int64_t idle = 0, was = -1;
    for (int n = 1;; n++) {
        pump(p, 1000);
        if (n == 10 && seekTo >= 0) {
            printf("seek to %.1f s\n", seekTo / 1000.0);
            p.seek(seekTo);
        }
        printf("%7.1f s of %.1f%s%s%s\n", last.posMs / 1000.0, last.durMs / 1000.0,
               last.paused ? " paused" : "", last.ended ? " ended" : "",
               last.error.empty() ? "" : (" error: " + last.error).c_str());
        fflush(stdout);
        if (last.ended || !last.error.empty())
            return 0;
        idle = last.posMs == was ? idle + 1 : 0;
        was = last.posMs;
        if (idle >= 10)
            return printf("stuck\n"), 1;
    }
}

int main(int argc, char **argv)
{
    if (argc < 2 || argc > 5)
        return fprintf(stderr, "usage: playcheck in.mp4 [broken.mp4] | --more CORPUS_DIR | "
                               "--play FILE [FROM_MS [SEEK_MS]]\n"),
               2;
    int fds[2];
    if (pipe(fds))
        return 1;
    wakeR = fds[0];
    fcntl(wakeR, F_SETFL, O_NONBLOCK);
    if (std::string(argv[1]) == "--more")
        return more(argv[2], fds[1]);
    if (std::string(argv[1]) == "--play")
        return follow(argv[2], argc >= 4 ? strtoll(argv[3], nullptr, 10) : 0,
                      argc == 5 ? strtoll(argv[4], nullptr, 10) : -1, fds[1]);
    Player p(fds[1]);
    std::string why;
    if (!p.open(argv[1], 302, 170, why))
        return fprintf(stderr, "open: %s\n", why.c_str()), 1;
    pump(p, 2000);
    check(pictures > 50 && last.posMs >= 1000 && !last.paused, "plays at its pace");
    p.pause(true);
    pump(p, 300);
    int before = pictures;
    pump(p, 700);
    check(pictures == before && last.paused, "a pause holds the picture");
    p.seek(5000);
    pump(p, 500);
    check(pictures == before + 1 && last.posMs >= 5000 && last.paused, "a paused seek shows one picture");
    p.pause(false);
    pump(p, 1000);
    check(last.posMs > 5500 && !last.paused, "plays on from there");
    p.seek(last.durMs - 1000);
    pump(p, 2500);
    check(last.ended, "ends");
    p.pause(false);
    pump(p, 800);
    check(!last.ended && last.posMs < 1500, "plays again from the start");
    p.close();
    if (argc == 3) {
        last = Player::Status();
        if (!p.open(argv[2], 302, 170, why)) {
            check(true, "a broken file is refused at open");
        } else {
            pump(p, 6000);
            check(!last.error.empty(), "a picture that won't decode ends in an error");
            p.close();
        }
    }
    return fails ? 1 : 0;
}
