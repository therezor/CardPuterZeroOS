// A sensor for hosts without libcamera: a moving test pattern at 25 fps
// from a thread, as libcamera's own thread delivers frames. It proves the
// wire, the ring and the files against the Rust app (`make stub`).
// GH0ST_CAMD_STUB=nocamera answers as a Lite does. Any other value is a
// binary PGM to show in the middle of the picture, for the QR reader.
#include "camd.h"

#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <thread>
#include <unistd.h>

namespace camd {

namespace {

class Stub : public Backend {
public:
    explicit Stub(int wake) : wake_(wake) {}
    ~Stub() override { close(); }

    Fault open() override
    {
        const char *e = getenv("GH0ST_CAMD_STUB");
        return e && !strcmp(e, "nocamera") ? Fault::NoCamera : Fault::None;
    }
    std::string sensor() const override { return "stub"; }
    int fullW() const override { return 3280; }
    int fullH() const override { return 2464; }

    Fault preview(Mode, int w, int h, const Controls &) override
    {
        stop();
        w_ = w;
        h_ = h;
        px_.assign(size_t(w) * h, 0);
        loadPgm();
        run_ = true;
        thread_ = std::thread([this] { loop(); });
        return Fault::None;
    }

    void set(const Controls &) override {}

    Fault still(const Controls &c, Yuv420 &out, ShotMeta &meta, std::string &) override
    {
        stop();
        out.resize(1092, 820); // not a whole MCU wide or tall: the padding runs
        for (int y = 0; y < out.h; y++)
            for (int x = 0; x < out.w; x++)
                out.y[size_t(y) * out.w + x] = uint8_t((x + y) / 5);
        meta.exposure_us = 10000;
        meta.gain = 1.0f;
        meta.zoom = c.zoom;
        meta.ev = c.ev;
        return Fault::None;
    }

    void stop() override
    {
        run_ = false;
        if (thread_.joinable())
            thread_.join();
    }

    void close() override { stop(); }

    void frames(const std::function<void(const View &)> &sink,
                const std::function<bool(const VideoFrame &)> &) override
    {
        std::lock_guard<std::mutex> l(mu_);
        if (!fresh_)
            return;
        fresh_ = false;
        View v{View::RGB565, w_, h_, {reinterpret_cast<const uint8_t *>(px_.data())}, {w_ * 2}};
        sink(v);
    }

private:
    void loadPgm()
    {
        const char *path = getenv("GH0ST_CAMD_STUB");
        FILE *f = path ? fopen(path, "rb") : nullptr;
        int w = 0, h = 0;
        if (f && fscanf(f, "P5 %d %d 255", &w, &h) == 2 && w > 0 && h > 0 && w <= 4096 &&
            h <= 4096 && fgetc(f) != EOF) {
            pgm_.w = w;
            pgm_.h = h;
            pgm_.y.assign(size_t(w) * h, 255);
            (void)!fread(pgm_.y.data(), 1, pgm_.y.size(), f);
        }
        if (f)
            fclose(f);
    }

    void loop()
    {
        for (int n = 0; run_; n++) {
            {
                std::lock_guard<std::mutex> l(mu_);
                for (int y = 0; y < h_; y++)
                    for (int x = 0; x < w_; x++)
                        px_[size_t(y) * w_ + x] = uint16_t(((x + n) & 31) << 11 | (y & 63) << 5);
                for (int y = 0; y < std::min(h_, pgm_.h); y++)
                    for (int x = 0; x < std::min(w_, pgm_.w); x++) {
                        uint8_t g = pgm_.y[size_t(y) * pgm_.w + x];
                        px_[size_t(y + std::max(0, h_ - pgm_.h) / 2) * w_ + x +
                            std::max(0, w_ - pgm_.w) / 2] = pack565(g, g, g);
                    }
                fresh_ = true;
            }
            (void)!::write(wake_, "f", 1);
            std::this_thread::sleep_for(std::chrono::milliseconds(40));
        }
    }

    int wake_;
    int w_ = 0, h_ = 0;
    std::vector<uint16_t> px_;
    Yuv420 pgm_;
    bool fresh_ = false;
    std::atomic<bool> run_{false};
    std::mutex mu_;
    std::thread thread_;
};

} // namespace

std::unique_ptr<Backend> makeBackend(int wakeFd)
{
    return std::make_unique<Stub>(wakeFd);
}

int probe(const char *)
{
    fprintf(stderr, "gh0st-camd: --probe needs the libcamera build\n");
    return 2;
}

} // namespace camd
