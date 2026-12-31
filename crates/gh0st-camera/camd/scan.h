// Reads QR codes in the camera's frames, on a thread of its own. ZBar does
// the reading; it loads with the first scan (native/av/lazy.h).
#pragma once

#include "pix.h"

#include <condition_variable>
#include <cstdint>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

namespace camd {

// A frame's brightness, rows packed.
struct Luma {
    int w = 0, h = 0;
    std::vector<uint8_t> y;
};

// `v`'s brightness into `out`, whose memory is used again. False when the
// frame has none we can read.
bool lumaOf(const gh0st::View &v, Luma &out);

// The text as one field of the link: UTF-8, and the Latin-1 some makers
// write turned into it. Empty when it is too long or has control characters,
// as no Wi-Fi code does.
std::string qrField(const std::string &raw);

class Scanner {
public:
    // Writes a byte to `wake` when a code is read.
    explicit Scanner(int wake) : wake_(wake) {}
    ~Scanner() { stop(); }

    // False when ZBar isn't installed.
    bool start();
    void stop();
    bool running() const { return thread_.joinable(); }
    // True when the next frame should come: the last one is read, and the
    // CPU had its pause.
    bool wants(uint64_t nowMs);
    // Copies `v` and reads it on the thread.
    void push(const gh0st::View &v, uint64_t nowMs);
    // A code that came into view: once, and again after it was gone.
    bool take(std::string &field);

private:
    void run();

    int wake_;
    std::mutex mu_;
    std::condition_variable cv_;
    std::thread thread_;
    Luma frame_;
    bool full_ = false, quit_ = false, fresh_ = false;
    uint64_t next_ = 0, frameMs_ = 0;
    // The code in view and when it was last seen.
    std::string text_;
    uint64_t seenMs_ = 0;
};

// Every QR code in `l`, raw bytes. Needs ZBar; for the thread and the check.
class Reader {
public:
    Reader();
    ~Reader();
    Reader(const Reader &) = delete;
    static bool available();
    std::vector<std::string> read(const Luma &l);

private:
    void *scanner_, *image_;
};

} // namespace camd
