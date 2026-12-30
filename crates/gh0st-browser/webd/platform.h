// A display for WebKit with no screen behind it: each frame it paints
// comes to one callback as pixels in memory.
#pragma once

#include <functional>
#include <wpe/wpe-platform.h>

namespace webd {

// 0xXXRRGGBB, `stride` pixels from one row to the next.
struct Frame {
    const uint32_t *px;
    int w, h, stride;
    // Shown before: WebKit painted nothing since.
    bool again;
};

// The one display. `onFrame` runs for each frame, `fps` a second at most.
WPEDisplay *display(std::function<void(const Frame &)> onFrame, int fps);

// Runs onFrame again on the frame shown last, if there is one.
void again(WPEView *view);

} // namespace webd
