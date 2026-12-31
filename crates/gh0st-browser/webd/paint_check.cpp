// Checks paint.cpp on pictures made here: `make check`. With a number, times
// that many whole pages.
#include "paint.h"

#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <vector>

using namespace webd;

namespace {

int bad = 0;

void expect(bool ok, const char *what)
{
    printf("%s  %s\n", ok ? "ok" : "BAD", what);
    bad += !ok;
}

struct Page {
    int w, h;
    std::vector<uint32_t> px;
    Page(int w, int h, uint32_t c) : w(w), h(h), px(size_t(w + 5) * h, c) {}
    uint32_t &at(int x, int y) { return px[size_t(y) * (w + 5) + x]; }
    std::vector<uint16_t> shown(int left, int top, bool whole, int ow, int oh) const
    {
        std::vector<uint16_t> out(size_t(ow) * oh, 0x1234);
        paint({px.data(), w, h, w + 5, false}, left, top, whole, ow, oh, out.data());
        return out;
    }
};

struct Colour {
    double r = 0, g = 0, b = 0;
};

// What the eye makes of it: the average, 0 to 255.
Colour average(const std::vector<uint16_t> &v)
{
    Colour c;
    for (uint16_t p : v) {
        c.r += (p >> 11) * 255.0 / 31;
        c.g += (p >> 5 & 63) * 255.0 / 63;
        c.b += (p & 31) * 255.0 / 31;
    }
    double n = double(v.size());
    return {c.r / n, c.g / n, c.b / n};
}

bool all(const std::vector<uint16_t> &v, uint16_t c)
{
    for (uint16_t p : v)
        if (p != c)
            return false;
    return true;
}

bool near(double a, double b, double by) { return a - b < by && b - a < by; }

int time(int n)
{
    Page p(960, 510, 0xffffff);
    for (int y = 0; y < p.h; y++)
        for (int x = 0; x < p.w; x++)
            p.at(x, y) = uint32_t(x * 7919 + y * 104729) & 0xffffff;
    std::vector<uint16_t> out(320 * 170);
    for (bool whole : {true, false}) {
        auto t = std::chrono::steady_clock::now();
        for (int i = 0; i < n; i++)
            paint({p.px.data(), p.w, p.h, p.w + 5, false}, 0, 0, whole, 320, 170, out.data());
        std::chrono::duration<double, std::milli> d = std::chrono::steady_clock::now() - t;
        printf("%s %.2f ms a picture\n", whole ? "whole" : "close", d.count() / n);
    }
    return 0;
}

} // namespace

int main(int argc, char **argv)
{
    if (argc > 1)
        return time(atoi(argv[1]));
    for (bool whole : {false, true}) {
        printf("%s\n", whole ? "whole" : "close");
        expect(all(Page(96, 48, 0xffffff).shown(0, 0, whole, 32, 16), 0xffff), "white is white");
        expect(all(Page(96, 48, 0).shown(0, 0, whole, 32, 16), 0), "black is black");
        bool true_ = true;
        for (uint32_t v = 0; v < 256; v++) {
            Colour c = average(Page(96, 48, v << 16 | v << 8 | v).shown(0, 0, whole, 32, 16));
            true_ = true_ && near(c.r, v, 1) && near(c.g, v, 1) && near(c.b, v, 1);
        }
        expect(true_, "every grey stays grey");
        Colour c = average(Page(96, 48, 0x3c2415).shown(0, 0, whole, 32, 16));
        expect(near(c.r, 0x3c, 1) && near(c.g, 0x24, 1) && near(c.b, 0x15, 1), "brown stays brown");
    }

    Page thin(96, 48, 0xffffff);
    for (int y = 0; y < 48; y++)
        thin.at(49, y) = 0;
    auto v = thin.shown(0, 0, true, 32, 16);
    int plain = 255 * 2 / 3, line = 0;
    for (int y = 0; y < 16; y++)
        line += (v[size_t(y) * 32 + 16] >> 5 & 63) * 255 / 63;
    expect(line / 16 < plain - 15, "a thin line is darker than its share");
    expect(v[15] == 0xffff && v[17] == 0xffff, "and leaves the white beside it");

    Page two(40, 20, 0xff0000);
    for (int x = 0; x < 40; x++)
        two.at(x, 19) = 0x0000ff;
    v = two.shown(3, -4, false, 32, 28);
    expect(v[0] == 0xf800 && v[4 * 32] == 0xf800, "rows above it take the top's colour");
    expect(v[23 * 32] == 0x001f && v[27 * 32 + 31] == 0x001f, "rows below it the foot's");
    v = Page(96, 48, 0xffffff).shown(0, 24, true, 32, 16);
    expect(all(v, 0xffff), "a shrunk page may end early too");
    v = Page(96, 48, 0xffffff).shown(0, 480, true, 32, 16);
    expect(all(v, 0xffff), "or be out of sight");

    printf(bad ? "%d bad\n" : "all good\n", bad);
    return bad != 0;
}
