// Hosts have no sound server for us: no microphones, and playback is
// silent but keeps time, so the picture still plays at its pace.
#include "pulse.h"

#include <chrono>
#include <cstdlib>
#include <string>
#include <thread>

namespace gh0st {

std::vector<Source> sources()
{
    return {};
}

std::string autoSource(const std::vector<Source> &)
{
    return "";
}

PaIn::~PaIn() = default;
bool PaIn::open(const std::string &, int rate, int channels, std::string &why)
{
    rate_ = rate;
    bytesPerFrame_ = 2 * channels;
    why = "no sound server on this host";
    return false;
}
bool PaIn::read(int16_t *, int)
{
    return s_ != nullptr;
}
int64_t PaIn::latencyUs()
{
    return 0;
}
void PaIn::close() {}

PaOut::~PaOut() = default;
bool PaOut::open(int rate, int channels, std::string &why)
{
    // A test turns the server off, as when it is gone on a device.
    if (const char *v = getenv("GH0ST_STUB_SOUND"); v && std::string(v) == "off") {
        why = "no sound server";
        return false;
    }
    s_ = this;
    rate_ = rate;
    bytesPerFrame_ = 2 * channels;
    frames_ = 0;
    return true;
}
// Like a server's 100 ms buffer: the sound keeps real time, whatever the
// decoding between writes took. After a gap it starts over.
bool PaOut::write(const int16_t *, int frames)
{
    using namespace std::chrono;
    int64_t now = duration_cast<microseconds>(steady_clock::now().time_since_epoch()).count();
    if (frames_ == 0 || startUs_ + frames_ * 1000000 / rate_ < now) {
        startUs_ = now;
        frames_ = 0;
    }
    frames_ += frames;
    std::this_thread::sleep_for(microseconds(startUs_ + frames_ * 1000000 / rate_ - 100000 - now));
    return s_ != nullptr;
}
int64_t PaOut::latencyUs()
{
    return 0;
}
void PaOut::flush()
{
    frames_ = 0;
}
void PaOut::close()
{
    s_ = nullptr;
}

} // namespace gh0st
