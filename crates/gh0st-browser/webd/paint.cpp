#include "paint.h"

#include <algorithm>
#include <array>
#include <vector>

namespace webd {
namespace {

// A colour between two of the panel's becomes a fine mix of both. Cut off
// instead, greys turn green or blue.
struct Mix {
    std::array<std::array<uint8_t, 256>, 16> five, six;
    Mix()
    {
        for (int t = 0; t < 16; t++)
            for (int v = 0; v < 256; v++) {
                five[t][v] = (v * 31 * 32 + (2 * t + 1) * 255) / (255 * 32);
                six[t][v] = (v * 63 * 32 + (2 * t + 1) * 255) / (255 * 32);
            }
    }
};

const uint8_t ORDER[4][4] = {{0, 8, 2, 10}, {12, 4, 14, 6}, {3, 11, 1, 9}, {15, 7, 13, 5}};

// One row in the panel's colours. Green goes against the others, so the mix
// is even in brightness.
struct Row {
    const uint8_t *five[4], *six[4];
    Row(const Mix &m, int y)
    {
        for (int i = 0; i < 4; i++) {
            five[i] = m.five[ORDER[y & 3][i]].data();
            six[i] = m.six[15 - ORDER[y & 3][i]].data();
        }
    }
    uint16_t operator()(int x, int r, int g, int b) const
    {
        const uint8_t *f = five[x & 3];
        return f[r] << 11 | six[x & 3][g] << 5 | f[b];
    }
};

// `K` rows of the page as one: the sum of each square, colour by colour,
// with the first and the last twice for their missing neighbours.
template <int K> void sum(const Frame &f, int left, int top, int w, int16_t *__restrict out)
{
    const uint32_t *p[K];
    for (int j = 0; j < K; j++)
        p[j] = f.px + size_t(top + j) * f.stride + left;
    int16_t *o = out + 3;
    for (int x = 0; x < w; x++, o += 3) {
        // Red and blue in one number, green in another: nine fit.
        uint32_t rb = 0, g = 0;
        for (auto &q : p)
            for (int i = 0; i < K; i++) {
                uint32_t c = *q++;
                rb += c & 0xff00ff;
                g += c & 0xff00;
            }
        o[0] = rb >> 16;
        o[1] = g >> 8;
        o[2] = rb & 0xffff;
    }
    std::copy_n(out + 3, 3, out);
    std::copy_n(o - 3, 3, o);
}

// Small letters go grey as they shrink: what differs from its neighbours is
// taken half as far again. Then the sums of `K` by `K` are averages.
template <int K>
void sharpen(const int16_t *__restrict up, const int16_t *__restrict at,
             const int16_t *__restrict down, int n, uint8_t *__restrict out)
{
    const int most = 255 * K * K, part = (65536 + K * K - 1) / (K * K);
    for (int i = 0; i < n; i++) {
        int16_t round = up[i] + down[i] + at[i - 3] + at[i + 3];
        int16_t v = at[i] + ((4 * at[i] - round) >> 3);
        v = std::clamp<int16_t>(v, 0, most);
        out[i] = uint32_t(uint16_t(v)) * part >> 16;
    }
}

void plain(const Frame &f, const Row &row, bool above, int w, uint16_t *out)
{
    uint32_t p = f.px[above ? 0 : size_t(f.h - 1) * f.stride];
    for (int x = 0; x < w; x++)
        out[x] = row(x, (p >> 16) & 255, (p >> 8) & 255, p & 255);
}

template <int K>
void shrink(const Frame &f, const Mix &mix, int left, int top, int w, int h, uint16_t *out)
{
    auto has = [&](int y) { return top + y * K >= 0 && top + (y + 1) * K <= f.h; };
    // The row above, this one and the one below.
    std::vector<int16_t> rows[3];
    for (auto &r : rows)
        r.resize(size_t(w + 2) * 3);
    std::vector<uint8_t> line(size_t(w) * 3);
    bool ready = false;
    for (int y = 0; y < h; y++, out += w) {
        Row row(mix, y);
        if (!has(y)) {
            plain(f, row, top + y * K < 0, w, out);
            continue;
        }
        if (ready) {
            std::swap(rows[0], rows[1]);
            std::swap(rows[1], rows[2]);
        } else {
            sum<K>(f, left, top + y * K, w, rows[1].data());
            sum<K>(f, left, top + (has(y - 1) ? y - 1 : y) * K, w, rows[0].data());
            ready = true;
        }
        if (has(y + 1))
            sum<K>(f, left, top + (y + 1) * K, w, rows[2].data());
        else
            rows[2] = rows[1];
        sharpen<K>(rows[0].data() + 3, rows[1].data() + 3, rows[2].data() + 3, w * 3, line.data());
        const uint8_t *c = line.data();
        for (int x = 0; x < w; x++, c += 3)
            out[x] = row(x, c[0], c[1], c[2]);
    }
}

} // namespace

void paint(const Frame &f, int left, int top, bool whole, int w, int h, uint16_t *out)
{
    static const Mix mix;
    if (whole)
        return shrink<WIDE>(f, mix, left, top, w, h, out);
    for (int y = 0; y < h; y++, out += w) {
        Row row(mix, y);
        if (top + y < 0 || top + y >= f.h) {
            plain(f, row, top + y < 0, w, out);
            continue;
        }
        const uint32_t *p = f.px + size_t(top + y) * f.stride + left;
        for (int x = 0; x < w; x++)
            out[x] = row(x, (p[x] >> 16) & 255, (p[x] >> 8) & 255, p[x] & 255);
    }
}

} // namespace webd
