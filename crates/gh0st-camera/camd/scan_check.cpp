// Host checks of the QR reader: names and escapes come out as they went in,
// Latin-1 becomes UTF-8, a code is told once while it stays in view, and an
// empty frame has none. Skipped where ZBar isn't installed. `make check`
// builds and runs them.
#include "camd.h"
#include "scan.h"

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <thread>
#include <unistd.h>

namespace camd {
uint64_t nowMs()
{
    using namespace std::chrono;
    return duration_cast<milliseconds>(steady_clock::now().time_since_epoch()).count();
}
} // namespace camd

using namespace camd;

namespace {

// 29 x 29
const char *WIFI_CODE[] = {
    "11111110100011001010001111111",
    "10000010110001100111001000001",
    "10111010100011110001001011101",
    "10111010001001101100101011101",
    "10111010101010001111101011101",
    "10000010000101000111101000001",
    "11111110101010101010101111111",
    "00000000011101110001000000000",
    "10011111100010011001010010111",
    "10111101001110010100010010001",
    "00101010101001110101111001100",
    "10111101101010100111000110000",
    "11000010010000100010001010001",
    "11110001110101001100110111000",
    "11110010100101111110111101101",
    "00100001100100100001111001111",
    "00101010100101101010100001111",
    "10001001111111100100111111001",
    "11100011000000111110011011101",
    "11001101111001010000101011111",
    "11010110000010011110111110101",
    "00000000101101010100100010011",
    "11111110110011111011101010000",
    "10000010110100101101100011000",
    "10111010100011111101111110110",
    "10111010101101111000000010101",
    "10111010011010111011010110111",
    "10000010000001011011010011101",
    "11111110101111101011100111100",
};

// 21 x 21
const char *LATIN_CODE[] = {
    "111111101100101111111",
    "100000101100101000001",
    "101110100010001011101",
    "101110101000101011101",
    "101110100101001011101",
    "100000100011101000001",
    "111111101010101111111",
    "000000001101100000000",
    "101101110101101001011",
    "000000000000100100000",
    "101001100001010100011",
    "010010010001100001001",
    "110010110100001110110",
    "000000001100101110011",
    "111111101010000010100",
    "100000101011010011110",
    "101110100001100001010",
    "101110101111100110110",
    "101110101100101001100",
    "100000100100010011001",
    "111111101110111001100",
};

int failed = 0;

void expect(bool ok, const char *what)
{
    std::printf("%s %s\n", ok ? "ok  " : "FAIL", what);
    failed += !ok;
}

// The code in the middle of a grey 1280x720 frame, `px` pixels a module.
template <size_t N> Luma frame(const char *(&code)[N], int px, bool inverted = false)
{
    Luma l;
    l.w = 1280;
    l.h = 720;
    l.y.assign(size_t(l.w) * l.h, 120);
    int side = int(N + 8) * px, x0 = (l.w - side) / 2, y0 = (l.h - side) / 2;
    for (int y = 0; y < side; y++)
        for (int x = 0; x < side; x++) {
            int cx = x / px - 4, cy = y / px - 4;
            bool in = cx >= 0 && cy >= 0 && cx < int(N) && cy < int(N);
            bool dark = (in && code[cy][cx] == '1') != inverted;
            l.y[size_t(y0 + y) * l.w + x0 + x] = dark ? 40 : 210;
        }
    return l;
}

const char *WIFI_TEXT = "WIFI:T:WPA;S:QR-skúška\\;1;P:ab\\\\cd1234;;";

void readers()
{
    Reader r;
    for (int px : {3, 4, 8, 16}) {
        auto got = r.read(frame(WIFI_CODE, px));
        char what[64];
        std::snprintf(what, sizeof what, "%d pixels a module", px);
        expect(got.size() == 1 && qrField(got[0]) == WIFI_TEXT, what);
    }
    auto got = r.read(frame(LATIN_CODE, 6));
    expect(got.size() == 1 && qrField(got[0]) == "WIFI:S:Café;;", "Latin-1 becomes UTF-8");
    Luma none;
    none.w = 1280;
    none.h = 720;
    none.y.assign(1280 * 720, 90);
    expect(r.read(none).empty(), "an empty frame has no code");
}

void once()
{
    int fd[2];
    if (pipe(fd) != 0)
        return expect(false, "pipe");
    Scanner s(fd[1]);
    expect(s.start(), "the thread starts");
    Luma l = frame(WIFI_CODE, 8);
    // Rows with a margin, as the camera's.
    const int stride = l.w + 64;
    std::vector<uint8_t> mem(size_t(stride) * l.h);
    for (int y = 0; y < l.h; y++)
        std::copy_n(&l.y[size_t(y) * l.w], l.w, &mem[size_t(y) * stride]);
    gh0st::View v{gh0st::View::YUV420, l.w, l.h, {mem.data(), mem.data(), mem.data()}, {stride, 0, 0}};
    int told = 0;
    std::string field;
    for (int i = 0; i < 100; i++) {
        s.push(v, nowMs());
        std::this_thread::sleep_for(std::chrono::milliseconds(10));
        if (s.take(field))
            told++;
    }
    expect(told == 1 && field == WIFI_TEXT, "a code in view is told once");
    s.stop();
    expect(!s.running() && !s.wants(nowMs()), "it stops");
    expect(s.start(), "and starts again");
    told = 0;
    for (int i = 0; i < 50; i++) {
        s.push(v, nowMs());
        std::this_thread::sleep_for(std::chrono::milliseconds(10));
        told += s.take(field);
    }
    expect(told == 1, "a new scan tells it again");
}

} // namespace

int main()
{
    expect(qrField("a\tb").empty() && qrField("a\nb").empty(), "no control characters");
    expect(qrField(std::string(1025, 'a')).empty(), "nothing too long");
    expect(qrField("x\r\n") == "x", "a line end goes");
    if (!Reader::available()) {
        std::printf("skip the reader: no libzbar.so.0\n");
        return failed != 0;
    }
    readers();
    once();
    return failed != 0;
}
