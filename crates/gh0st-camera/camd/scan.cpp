#include "scan.h"
#include "camd.h"
#include "lazy.h"
#include "link.h"
#include "still.h"

#include <cstring>
#include <unistd.h>

// The part of zbar.h used here, so the build needs no libzbar-dev. The ABI
// has been the same since 0.10; the soname is libzbar.so.0.
extern "C" {
void *zbar_image_scanner_create(void);
void zbar_image_scanner_destroy(void *scanner);
int zbar_parse_config(const char *text, int *symbology, int *config, int *value);
int zbar_image_scanner_set_config(void *scanner, int symbology, int config, int value);
int zbar_scan_image(void *scanner, void *image);
void *zbar_image_create(void);
void zbar_image_destroy(void *image);
void zbar_image_set_format(void *image, unsigned long fourcc);
void zbar_image_set_size(void *image, unsigned width, unsigned height);
void zbar_image_set_data(void *image, const void *data, unsigned long len, void (*cleanup)(void *));
const void *zbar_image_first_symbol(const void *image);
const void *zbar_symbol_next(const void *symbol);
const char *zbar_symbol_get_data(const void *symbol);
unsigned zbar_symbol_get_data_length(const void *symbol);
}

namespace camd {

using namespace gh0st;

namespace {

const char *ZBAR = "libzbar.so.0";
// Between two reads, so that the preview keeps its share of the CPU.
const uint64_t PAUSE_MS = 100;
// A code out of view this long is new when it comes back.
const uint64_t GONE_MS = 2000;
// A Wi-Fi code is under 400 bytes; the link takes 2048 in small builds.
const size_t MAX_FIELD = 1024;

GH0ST_LAZY(ZBAR, zbar_image_scanner_create)
GH0ST_LAZY(ZBAR, zbar_image_scanner_destroy)
GH0ST_LAZY(ZBAR, zbar_parse_config)
GH0ST_LAZY(ZBAR, zbar_image_scanner_set_config)
GH0ST_LAZY(ZBAR, zbar_scan_image)
GH0ST_LAZY(ZBAR, zbar_image_create)
GH0ST_LAZY(ZBAR, zbar_image_destroy)
GH0ST_LAZY(ZBAR, zbar_image_set_format)
GH0ST_LAZY(ZBAR, zbar_image_set_size)
GH0ST_LAZY(ZBAR, zbar_image_set_data)
GH0ST_LAZY(ZBAR, zbar_image_first_symbol)
GH0ST_LAZY(ZBAR, zbar_symbol_next)
GH0ST_LAZY(ZBAR, zbar_symbol_get_data)
GH0ST_LAZY(ZBAR, zbar_symbol_get_data_length)

} // namespace

bool lumaOf(const View &v, Luma &out)
{
    if (v.fmt == View::YUV420) {
        const View::Area a = v.area();
        out.w = a.w;
        out.h = a.h;
        out.y.resize(size_t(a.w) * a.h);
        // Camera memory is uncached: whole rows, once.
        for (int y = 0; y < a.h; y++)
            memcpy(&out.y[size_t(y) * a.w], v.p[0] + size_t(a.y + y) * v.stride[0] + a.x, a.w);
    } else {
        Yuv420 full = viewToYuv(v);
        out.w = full.w;
        out.h = full.h;
        out.y = std::move(full.y);
    }
    return out.w > 0 && out.h > 0;
}

std::string qrField(const std::string &raw)
{
    std::string s = raw;
    if (!isUtf8(s)) {
        s.clear();
        for (unsigned char c : raw) {
            if (c < 0x80) {
                s += char(c);
            } else {
                s += char(0xc0 | c >> 6);
                s += char(0x80 | (c & 0x3f));
            }
        }
    }
    // A line end after the code says nothing.
    while (!s.empty() && (s.back() == '\n' || s.back() == '\r'))
        s.pop_back();
    if (s.size() > MAX_FIELD)
        return "";
    for (unsigned char c : s)
        if (c < 0x20 || c == 0x7f)
            return "";
    return s;
}

Reader::Reader() : scanner_(lz_zbar_image_scanner_create()), image_(lz_zbar_image_create())
{
    // Only QR; bytes as they are, since ZBar takes UTF-8 for Shift JIS and
    // garbles it; every second line, which halves the time and still reads
    // a module of 3 pixels.
    for (const char *c : {"disable", "qrcode.enable", "qrcode.binary", "x-density=2", "y-density=2"}) {
        int sym = 0, cfg = 0, val = 0;
        if (lz_zbar_parse_config(c, &sym, &cfg, &val) == 0)
            lz_zbar_image_scanner_set_config(scanner_, sym, cfg, val);
    }
    lz_zbar_image_set_format(image_, 0x30303859UL); // Y800
}

Reader::~Reader()
{
    lz_zbar_image_destroy(image_);
    lz_zbar_image_scanner_destroy(scanner_);
}

bool Reader::available() { return lazy::open(ZBAR); }

std::vector<std::string> Reader::read(const Luma &l)
{
    std::vector<std::string> all;
    lz_zbar_image_set_size(image_, unsigned(l.w), unsigned(l.h));
    lz_zbar_image_set_data(image_, static_cast<const void *>(l.y.data()),
                           static_cast<unsigned long>(l.y.size()),
                           static_cast<void (*)(void *)>(nullptr));
    if (lz_zbar_scan_image(scanner_, image_) > 0)
        for (const void *s = lz_zbar_image_first_symbol(image_); s; s = lz_zbar_symbol_next(s))
            all.emplace_back(lz_zbar_symbol_get_data(s), lz_zbar_symbol_get_data_length(s));
    return all;
}

bool Scanner::start()
{
    if (running())
        return true;
    if (!Reader::available())
        return false;
    quit_ = full_ = fresh_ = false;
    next_ = 0;
    text_.clear();
    thread_ = std::thread([this] { run(); });
    return true;
}

void Scanner::stop()
{
    if (!running())
        return;
    {
        std::lock_guard<std::mutex> l(mu_);
        quit_ = true;
    }
    cv_.notify_one();
    thread_.join();
    // The last frame is a megabyte.
    frame_ = Luma();
}

bool Scanner::wants(uint64_t nowMs)
{
    std::lock_guard<std::mutex> l(mu_);
    return running() && !full_ && nowMs >= next_;
}

void Scanner::push(const View &v, uint64_t nowMs)
{
    // The thread leaves the frame alone until full_.
    if (!wants(nowMs) || !lumaOf(v, frame_))
        return;
    {
        std::lock_guard<std::mutex> l(mu_);
        full_ = true;
        frameMs_ = nowMs;
    }
    cv_.notify_one();
}

bool Scanner::take(std::string &field)
{
    std::lock_guard<std::mutex> l(mu_);
    if (!fresh_)
        return false;
    fresh_ = false;
    field = qrField(text_);
    return true;
}

void Scanner::run()
{
    Reader reader;
    for (;;) {
        {
            std::unique_lock<std::mutex> l(mu_);
            cv_.wait(l, [this] { return quit_ || full_; });
            if (quit_)
                return;
        }
        uint64_t t0 = nowMs();
        std::vector<std::string> codes = reader.read(frame_);
        bool tell = false;
        {
            std::lock_guard<std::mutex> l(mu_);
            full_ = false;
            next_ = frameMs_ + (nowMs() - t0) + PAUSE_MS;
            if (!codes.empty()) {
                // With two in view, the one told already stays the one.
                bool same = false;
                for (const std::string &c : codes)
                    same = same || c == text_;
                if (!same || t0 - seenMs_ > GONE_MS) {
                    if (!same)
                        text_ = codes[0];
                    fresh_ = tell = true;
                }
                seenMs_ = t0;
            }
        }
        if (tell)
            (void)!::write(wake_, "q", 1);
    }
}

} // namespace camd
